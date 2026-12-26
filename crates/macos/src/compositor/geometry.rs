//! Where a quad lies on the target, and what a clip leaves of it.
//!
//! Tiles of one layer come as separate quads. Two of them have an edge in
//! common, but each computes it with a matrix of its own, so the ends can
//! differ by a rounding. The rasterizer draws each pixel of a common edge
//! exactly once only if both quads have the same ends: [`Weld`] makes them the
//! same.

use std::collections::HashMap;

use super::picture::{Clip, MAX_ROUNDED, RoundedBox};

/// Points with a smaller `w` are too close to the viewer, or behind.
pub(super) const NEAREST_W: f64 = 1.0 / 1024.0;

/// The largest coordinate (in px) of a corner. A quad with a larger one is not
/// drawn.
const FARTHEST: f64 = 1e7;

/// The steps of 1 px that corners are rounded to.
const STEPS: f64 = 256.0;

/// A rectangle: left, top, right, bottom.
pub(super) type Edges = [i32; 4];

/// A corner in homogeneous px of the target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Corner {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
}

/// A quad on the target. The corners are in the order of a triangle strip:
/// top-left, top-right, bottom-left, bottom-right of the source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placed {
    pub(super) corners: [Corner; 4],
    /// The corners in px of the texture.
    pub(super) texels: [[f64; 2]; 4],
    /// Whole px from the texture to the target, if the matrix does nothing else.
    pub(super) exact: Option<(i32, i32)>,
}

impl Placed {
    /// Maps `source` (x, y, width, height) of a texture of `size` px. `None` if
    /// nothing of it can be visible or a number is not usable.
    pub(super) fn new(source: [f32; 4], matrix: [f32; 9], size: (u32, u32)) -> Option<Placed> {
        let finite = |v: &f32| v.is_finite();
        if !source.iter().all(finite) || !matrix.iter().all(finite) {
            return None;
        }
        let mut m = matrix.map(f64::from);
        let affine = m[6] == 0.0 && m[7] == 0.0;
        if affine {
            if m[8] <= 0.0 {
                return None;
            }
            let w = m[8];
            m = m.map(|v| v / w);
            if let Some(exact) = translated(cut(source, size, 0.0)?, &m) {
                return Some(exact);
            }
        }
        // The bilinear samples at the edge of the texture fade over 1 px.
        let texels = corners_of(cut(source, size, 1.0)?);
        let corners = texels.map(|[x, y]| map(&m, x, y));
        let far = |c: &Corner| c.x.abs().max(c.y.abs()).max(c.w.abs()) > FARTHEST;
        if corners.iter().any(far) || corners.iter().all(|c| c.w <= NEAREST_W) {
            return None;
        }
        let round = |v: f64| {
            if affine {
                (v * STEPS).round() / STEPS
            } else {
                v
            }
        };
        Some(Placed {
            corners: corners.map(|c| Corner {
                x: round(c.x),
                y: round(c.y),
                w: c.w,
            }),
            texels,
            exact: None,
        })
    }

    /// A rectangle of px of the target that shows `size` px of a texture from
    /// its top-left corner.
    pub(super) fn stretched(area: Edges, size: (u32, u32)) -> Placed {
        let [left, top, right, bottom] = area.map(f64::from);
        Placed {
            corners: corners_of([left, top, right, bottom]).map(|[x, y]| Corner { x, y, w: 1.0 }),
            texels: corners_of([0.0, 0.0, f64::from(size.0), f64::from(size.1)]),
            exact: None,
        }
    }

    /// A rectangle of px of the target that shows the px of a texture whose
    /// top-left corner is at `origin`.
    pub(super) fn copied(area: Edges, origin: (i32, i32)) -> Placed {
        let mut placed = Placed::stretched(area, (0, 0));
        placed.exact = Some(origin);
        placed
    }

    /// The px that the quad can touch.
    pub(super) fn bounds(&self) -> Edges {
        if self.corners.iter().any(|c| c.w <= NEAREST_W) {
            return [i32::MIN, i32::MIN, i32::MAX, i32::MAX];
        }
        let least = |f: fn(&Corner) -> f64| self.corners.iter().map(f).fold(f64::MAX, f64::min);
        let most = |f: fn(&Corner) -> f64| self.corners.iter().map(f).fold(f64::MIN, f64::max);
        [
            least(|c| c.x / c.w).floor() as i32,
            least(|c| c.y / c.w).floor() as i32,
            most(|c| c.x / c.w).ceil() as i32,
            most(|c| c.y / c.w).ceil() as i32,
        ]
    }
}

/// `source` as left, top, right, bottom without what is more than `border` px
/// outside a texture of `size` px.
fn cut(source: [f32; 4], size: (u32, u32), border: f64) -> Option<[f64; 4]> {
    let [x, y, width, height] = source.map(f64::from);
    let left = x.max(-border);
    let top = y.max(-border);
    let right = (x + width).min(f64::from(size.0) + border);
    let bottom = (y + height).min(f64::from(size.1) + border);
    (width > 0.0 && height > 0.0 && left < right && top < bottom)
        .then_some([left, top, right, bottom])
}

/// The corners of a rectangle in the order of a triangle strip.
fn corners_of([left, top, right, bottom]: [f64; 4]) -> [[f64; 2]; 4] {
    [[left, top], [right, top], [left, bottom], [right, bottom]]
}

fn map(m: &[f64; 9], x: f64, y: f64) -> Corner {
    Corner {
        x: m[0] * x + m[1] * y + m[2],
        y: m[3] * x + m[4] * y + m[5],
        w: m[6] * x + m[7] * y + m[8],
    }
}

/// The quad if the affine matrix `m` moves it by whole px (after a rounding to
/// 1/256 px).
fn translated(source: [f64; 4], m: &[f64; 9]) -> Option<Placed> {
    let texels = corners_of(source);
    let moved = texels.map(|[x, y]| {
        let c = map(m, x, y);
        [c.x - x, c.y - y]
    });
    let by = moved[0].map(f64::round);
    let whole =
        |[x, y]: &[f64; 2]| (x - by[0]).abs() <= 0.5 / STEPS && (y - by[1]).abs() <= 0.5 / STEPS;
    if !moved.iter().all(whole) || by.iter().any(|v| v.abs() > FARTHEST) {
        return None;
    }
    Some(Placed {
        corners: texels.map(|[x, y]| Corner {
            x: x + by[0],
            y: y + by[1],
            w: 1.0,
        }),
        texels,
        exact: Some((by[0] as i32, by[1] as i32)),
    })
}

/// The corners of the quads of one surface. A corner that is almost at the
/// place of an earlier one gets that one's place.
#[derive(Debug, Default)]
pub(super) struct Weld {
    /// The corners without perspective, by their cell of 1/64 px.
    flat: HashMap<(i64, i64), [f64; 2]>,
    /// The corners with perspective.
    deep: Vec<Corner>,
}

impl Weld {
    /// The cells of 1 px.
    const CELLS: f64 = 64.0;

    /// The most corners with perspective that are compared.
    const DEEP: usize = 1024;

    /// Joins the corners of `placed` with the earlier ones.
    pub(super) fn join(&mut self, placed: &mut Placed) {
        // Whole px stay as they are, but others may join them.
        let keep = placed.exact.is_some();
        for corner in &mut placed.corners {
            let joined = if corner.w == 1.0 {
                self.join_flat(*corner)
            } else {
                self.join_deep(*corner)
            };
            if !keep {
                *corner = joined;
            }
        }
    }

    /// Two corners less than half a cell apart are always joined.
    fn join_flat(&mut self, corner: Corner) -> Corner {
        let (x, y) = (corner.x * Self::CELLS, corner.y * Self::CELLS);
        let (column, row) = (x.floor(), y.floor());
        let beside = |at: f64, cell: f64| if at - cell < 0.5 { -1 } else { 1 };
        let (dx, dy) = (beside(x, column), beside(y, row));
        let cell = (column as i64, row as i64);
        let found = [(0, 0), (dx, 0), (0, dy), (dx, dy)]
            .iter()
            .find_map(|(dx, dy)| self.flat.get(&(cell.0 + dx, cell.1 + dy)));
        if let Some(&[x, y]) = found {
            return Corner { x, y, w: 1.0 };
        }
        self.flat.insert(cell, [corner.x, corner.y]);
        corner
    }

    fn join_deep(&mut self, corner: Corner) -> Corner {
        let near = |a: f64, b: f64, by: f64| (a - b).abs() <= by + 1e-6 * a.abs();
        let place = corner.w.abs().max(NEAREST_W) / Self::CELLS;
        let start = self.deep.len().saturating_sub(Self::DEEP);
        let found = self.deep[start..].iter().rev().find(|c| {
            near(c.x, corner.x, place) && near(c.y, corner.y, place) && near(c.w, corner.w, 1e-6)
        });
        if let Some(found) = found {
            return *found;
        }
        self.deep.push(corner);
        corner
    }
}

/// The px that are in both rectangles; `None` if there are none.
pub(super) fn intersect(a: Edges, b: Edges) -> Option<Edges> {
    let both = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (both[0] < both[2] && both[1] < both[3]).then_some(both)
}

/// The rounded boxes of `clip` that change something inside `area`, with radii
/// that fit. `None` if nothing is visible.
pub(super) fn rounded_in(clip: &Clip, area: Edges) -> Option<Vec<RoundedBox>> {
    if clip.rounded.len() > MAX_ROUNDED {
        log::warn!("compositor: a clip with {} boxes", clip.rounded.len());
        return None;
    }
    let mut boxes = Vec::new();
    for rounded in &clip.rounded {
        let rounded = usable(rounded)?;
        let [left, top, right, bottom] = rounded.rect;
        let [l, t, r, b] = area.map(|v| v as f32);
        if left >= r || top >= b || right <= l || bottom <= t {
            return None;
        }
        if cuts(&rounded, [l, t, r, b]) {
            boxes.push(rounded);
        }
    }
    Some(boxes)
}

/// The box with finite numbers and radii that fit; `None` if it is empty.
fn usable(rounded: &RoundedBox) -> Option<RoundedBox> {
    if rounded.rect.iter().any(|v| v.is_nan()) {
        return None;
    }
    let rect = rounded.rect.map(|v| v.clamp(-1e7, 1e7));
    let (width, height) = (rect[2] - rect[0], rect[3] - rect[1]);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let mut radii = rounded.radii.map(|(x, y)| {
        // `max` gives 0 for NaN.
        let (x, y) = (x.max(0.0).min(width), y.max(0.0).min(height));
        if x > 0.0 && y > 0.0 {
            (x, y)
        } else {
            (0.0, 0.0)
        }
    });
    let shrink = [
        width / (radii[0].0 + radii[1].0),
        width / (radii[3].0 + radii[2].0),
        height / (radii[0].1 + radii[3].1),
        height / (radii[1].1 + radii[2].1),
    ]
    .into_iter()
    .fold(1.0_f32, f32::min);
    for (x, y) in &mut radii {
        *x *= shrink;
        *y *= shrink;
    }
    Some(RoundedBox { rect, radii })
}

/// True if some of the area is outside the box.
fn cuts(rounded: &RoundedBox, [l, t, r, b]: [f32; 4]) -> bool {
    let [left, top, right, bottom] = rounded.rect;
    let [tl, tr, br, bl] = rounded.radii;
    l < left
        || t < top
        || r > right
        || b > bottom
        || (l < left + tl.0 && t < top + tl.1)
        || (r > right - tr.0 && t < top + tr.1)
        || (r > right - br.0 && b > bottom - br.1)
        || (l < left + bl.0 && b > bottom - bl.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn a_translation_by_whole_px_is_exact() {
        let mut m = ONE;
        (m[2], m[5]) = (7.001, -3.0);
        let placed = Placed::new([1.0, 1.0, 8.0, 8.0], m, (10, 10)).expect("placed");
        assert_eq!(placed.exact, Some((7, -3)));
        assert_eq!(placed.bounds(), [8, -2, 16, 6]);
        m[2] = 7.01;
        let placed = Placed::new([1.0, 1.0, 8.0, 8.0], m, (10, 10)).expect("placed");
        assert_eq!(placed.exact, None);
        // The same map with another scale of the homogeneous numbers.
        let double = ONE.map(|v| v * 2.0);
        let placed = Placed::new([0.0, 0.0, 4.0, 4.0], double, (4, 4)).expect("placed");
        assert_eq!(placed.exact, Some((0, 0)));
    }

    #[test]
    fn unusable_numbers_place_nothing() {
        let source = [0.0, 0.0, 4.0, 4.0];
        for k in 0..9 {
            for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                let mut m = ONE;
                m[k] = v;
                assert_eq!(Placed::new(source, m, (4, 4)), None);
            }
        }
        let mut m = ONE;
        m[8] = -1.0;
        assert_eq!(Placed::new(source, m, (4, 4)), None);
        m[2] = 1e30;
        m[8] = 1.0;
        assert_eq!(Placed::new(source, m, (4, 4)), None);
        for bad in [
            [0.0, 0.0, 0.0, 4.0],
            [0.0, 0.0, 4.0, -1.0],
            [9.0, 0.0, 4.0, 4.0],
            [f32::NAN, 0.0, 4.0, 4.0],
        ] {
            assert_eq!(Placed::new(bad, ONE, (4, 4)), None);
        }
    }

    #[test]
    fn corners_that_differ_by_a_rounding_are_joined() {
        let mut weld = Weld::default();
        let at = |x: f64, y: f64, w: f64| Corner { x, y, w };
        let first = weld.join_flat(at(10.0, 20.0, 1.0));
        for d in [-0.007, -0.001, 0.001, 0.007] {
            assert_eq!(weld.join_flat(at(10.0 + d, 20.0 - d, 1.0)), first);
        }
        assert_ne!(weld.join_flat(at(10.1, 20.0, 1.0)), first);
        let deep = weld.join_deep(at(500.0, -90.0, 0.25));
        assert_eq!(weld.join_deep(at(500.001, -90.0, 0.25)), deep);
        assert_ne!(weld.join_deep(at(500.1, -90.0, 0.25)), deep);
    }

    #[test]
    fn radii_that_do_not_fit_shrink_together() {
        let rounded = RoundedBox {
            rect: [0.0, 0.0, 10.0, 20.0],
            radii: [(10.0, 10.0), (10.0, 10.0), (f32::NAN, 3.0), (-1.0, 3.0)],
        };
        let radii = usable(&rounded).expect("a box").radii;
        assert_eq!(radii, [(5.0, 5.0), (5.0, 5.0), (0.0, 0.0), (0.0, 0.0)]);
    }

    #[test]
    fn only_boxes_that_cut_the_area_are_kept() {
        let rounded = RoundedBox {
            rect: [0.0, 0.0, 100.0, 100.0],
            radii: [(10.0, 10.0); 4],
        };
        let clip = Clip {
            rect: [0, 0, 100, 100],
            rounded: vec![rounded],
        };
        let kept = |area| rounded_in(&clip, area).map(|b| b.len());
        assert_eq!(kept([0, 10, 100, 90]), Some(0));
        assert_eq!(kept([0, 9, 100, 90]), Some(1));
        assert_eq!(kept([10, 0, 90, 100]), Some(0));
        assert_eq!(kept([100, 0, 190, 100]), None);
    }
}
