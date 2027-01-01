//! Geometry types in CSS pixels.

use std::ops::{Add, Sub};

/// Clamps a length or coordinate in px to the range that layout produces
/// (see [`swb_style::Length::MAX_PX`]); NaN becomes 0. Lengths from styles
/// are already clamped; this is for values that layout derives from them
/// (line heights, offsets, the scroll size).
pub(crate) fn clamp_length(v: f32) -> f32 {
    swb_style::Length::clamp_px(v)
}

/// The cubic Bézier factor for a quarter of a circle: the control points
/// are this fraction of the radius away from the end points along the
/// tangents (4/3 · tan(π/8)).
pub const KAPPA: f32 = 0.552_284_8;

/// A point.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    /// Horizontal coordinate.
    pub x: f32,
    /// Vertical coordinate (down is positive).
    pub y: f32,
}

impl Point {
    /// Creates a point.
    pub const fn new(x: f32, y: f32) -> Self {
        Point { x, y }
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
}

/// A size.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Size {
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Size {
    /// Creates a size.
    pub const fn new(width: f32, height: f32) -> Self {
        Size { width, height }
    }
}

/// An axis-aligned rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}

impl Rect {
    /// Creates a rectangle.
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// The corners, clockwise from the top left.
    pub fn corners(&self) -> [Point; 4] {
        [
            Point::new(self.x, self.y),
            Point::new(self.right(), self.y),
            Point::new(self.right(), self.bottom()),
            Point::new(self.x, self.bottom()),
        ]
    }

    /// The top-left corner.
    pub fn origin(&self) -> Point {
        Point::new(self.x, self.y)
    }

    /// The right edge.
    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    /// True if `self` contains all of `inner`, up to `epsilon` on each edge.
    pub fn contains_rect(&self, inner: &Rect, epsilon: f32) -> bool {
        self.x <= inner.x + epsilon
            && self.y <= inner.y + epsilon
            && self.right() >= inner.right() - epsilon
            && self.bottom() >= inner.bottom() - epsilon
    }

    /// The bottom edge.
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    /// This rectangle in the coordinates of a box whose top-left corner is
    /// at `origin`.
    #[must_use]
    pub fn relative_to(&self, origin: Point) -> Rect {
        Rect::new(
            self.x - origin.x,
            self.y - origin.y,
            self.width,
            self.height,
        )
    }

    /// This rectangle grown by `by` on every side (shrunk if negative).
    #[must_use]
    pub fn outset(&self, by: f32) -> Rect {
        Rect::new(
            self.x - by,
            self.y - by,
            self.width + 2.0 * by,
            self.height + 2.0 * by,
        )
    }

    /// This rectangle moved by `offset`.
    #[must_use]
    pub fn translate(&self, offset: Point) -> Rect {
        Rect::new(
            self.x + offset.x,
            self.y + offset.y,
            self.width,
            self.height,
        )
    }

    /// True if the point is inside (left/top edges inclusive).
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    /// The smallest rectangle that contains both.
    #[must_use]
    pub fn union(&self, other: &Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    /// The intersection, or `None` if the rectangles do not overlap.
    #[must_use]
    pub fn intersection(&self, other: &Rect) -> Option<Rect> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
    }

    /// This rectangle shrunk by `sides`.
    #[must_use]
    pub fn inset(&self, sides: &Edges) -> Rect {
        Rect::new(
            self.x + sides.left,
            self.y + sides.top,
            (self.width - sides.left - sides.right).max(0.0),
            (self.height - sides.top - sides.bottom).max(0.0),
        )
    }
}

/// A transform of the plane. An affine one maps (x, y) to (a·x + c·y + e,
/// b·x + d·y + f), as CSS `matrix(a, b, c, d, e, f)`. The projection of a
/// 3D transform with a perspective divides both by w = g·x + h·y + i; the
/// points with w <= 0 are behind the eye (CSS Transforms 2 §9).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix {
    /// Horizontal scale.
    pub a: f32,
    /// Vertical shear.
    pub b: f32,
    /// Horizontal shear.
    pub c: f32,
    /// Vertical scale.
    pub d: f32,
    /// Horizontal translation.
    pub e: f32,
    /// Vertical translation.
    pub f: f32,
    /// The horizontal factor of w; 0 in an affine matrix.
    pub g: f32,
    /// The vertical factor of w; 0 in an affine matrix.
    pub h: f32,
    /// The constant part of w; 1 in an affine matrix.
    pub i: f32,
}

// The names of the entries are those of CSS `matrix(a, b, c, d, e, f)`.
#[allow(clippy::many_single_char_names)]
impl Matrix {
    /// The identity.
    pub const IDENTITY: Matrix = Matrix::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0);

    /// Creates an affine matrix.
    pub const fn new(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> Self {
        Matrix {
            a,
            b,
            c,
            d,
            e,
            f,
            g: 0.0,
            h: 0.0,
            i: 1.0,
        }
    }

    /// The matrix with the columns `x`, `y` and `one` (each with the
    /// entries of x, y and w): affine if w does not depend on the point
    /// and is positive.
    pub fn projective(x: [f64; 3], y: [f64; 3], one: [f64; 3]) -> Self {
        let k = if x[2] == 0.0 && y[2] == 0.0 && one[2] > 0.0 {
            one[2]
        } else {
            1.0
        };
        let v = |v: f64| (v / k) as f32;
        Matrix {
            a: v(x[0]),
            b: v(x[1]),
            c: v(y[0]),
            d: v(y[1]),
            e: v(one[0]),
            f: v(one[1]),
            g: v(x[2]),
            h: v(y[2]),
            i: v(one[2]),
        }
    }

    /// The columns, as [`Matrix::projective`] takes them.
    fn columns(&self) -> [[f64; 3]; 3] {
        [
            [self.a, self.b, self.g].map(f64::from),
            [self.c, self.d, self.h].map(f64::from),
            [self.e, self.f, self.i].map(f64::from),
        ]
    }

    /// True if the matrix has no perspective.
    pub fn is_affine(&self) -> bool {
        self.g == 0.0 && self.h == 0.0 && self.i == 1.0
    }

    /// A translation.
    pub const fn translate(x: f32, y: f32) -> Self {
        Matrix::new(1.0, 0.0, 0.0, 1.0, x, y)
    }

    /// The product `self × other`: `other` is applied first.
    #[must_use]
    pub fn multiply(&self, other: &Matrix) -> Matrix {
        // f64, so that large factors do not lose the small ones.
        if !(self.is_affine() && other.is_affine()) {
            let m = self.columns();
            let [x, y, one] = other
                .columns()
                .map(|v| std::array::from_fn(|r| m[0][r] * v[0] + m[1][r] * v[1] + m[2][r] * v[2]));
            return Matrix::projective(x, y, one);
        }
        // The affine path of the matrices without a perspective, as before
        // 3D transforms.
        let (a, b, c, d, e, f) = (
            f64::from(self.a),
            f64::from(self.b),
            f64::from(self.c),
            f64::from(self.d),
            f64::from(self.e),
            f64::from(self.f),
        );
        let (oa, ob, oc, od, oe, of) = (
            f64::from(other.a),
            f64::from(other.b),
            f64::from(other.c),
            f64::from(other.d),
            f64::from(other.e),
            f64::from(other.f),
        );
        Matrix::new(
            (a * oa + c * ob) as f32,
            (b * oa + d * ob) as f32,
            (a * oc + c * od) as f32,
            (b * oc + d * od) as f32,
            (a * oe + c * of + e) as f32,
            (b * oe + d * of + f) as f32,
        )
    }

    /// The factor w of a point: 1 in an affine matrix, not positive behind
    /// the eye.
    fn w(&self, p: Point) -> f32 {
        self.g * p.x + self.h * p.y + self.i
    }

    /// The image of a point. (A point behind the eye has one too, which
    /// nobody sees; `getBoundingClientRect` of Chrome counts it.)
    pub fn apply(&self, p: Point) -> Point {
        let image = self.apply_affine(p);
        if self.is_affine() {
            return image;
        }
        // A point on the eye plane (w = 0) divides by a tiny w of its
        // sign, so that it goes far away like in Chromium, not to 0.
        let w = self.w(p);
        let w = if w.abs() < 1e-9 {
            1e-9_f32.copysign(w)
        } else {
            w
        };
        Point::new(finite(image.x / w), finite(image.y / w))
    }

    /// The image of a point that the eye can see; `None` behind the eye.
    pub fn apply_visible(&self, p: Point) -> Option<Point> {
        (self.is_affine() || self.w(p) > 0.0).then(|| self.apply(p))
    }

    /// The bounding box of the image of a rectangle.
    pub fn map_rect(&self, r: &Rect) -> Rect {
        if self.is_translation() {
            return r.translate(Point::new(self.e, self.f));
        }
        if !self.is_affine() {
            return bounding_box(r.corners().map(|p| self.apply(p))).unwrap_or_default();
        }
        let corners = [
            self.apply_affine(Point::new(r.x, r.y)),
            self.apply_affine(Point::new(r.right(), r.y)),
            self.apply_affine(Point::new(r.x, r.bottom())),
            self.apply_affine(Point::new(r.right(), r.bottom())),
        ];
        let (mut x0, mut y0) = (corners[0].x, corners[0].y);
        let (mut x1, mut y1) = (x0, y0);
        for p in &corners[1..] {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// The affine part of [`Matrix::apply`].
    fn apply_affine(&self, p: Point) -> Point {
        Point::new(
            self.a * p.x + self.c * p.y + self.e,
            self.b * p.x + self.d * p.y + self.f,
        )
    }

    /// The bounding box of the part of the image of a rectangle that the
    /// eye can see: [`Matrix::map_rect`] unless a part is behind the eye.
    /// Empty if nothing is visible.
    pub fn map_visible(&self, r: &Rect) -> Rect {
        /// The nearest that a point comes to the eye: w is 1 in the plane
        /// of the page.
        const NEAR: f32 = 1.0 / 1024.0;
        if self.is_affine() {
            return self.map_rect(r);
        }
        let corners = r.corners();
        if corners.iter().all(|p| self.w(*p) >= NEAR) {
            return self.map_rect(r);
        }
        // The edges, cut where w is NEAR.
        let mut points = Vec::with_capacity(8);
        for (at, p) in corners.iter().enumerate() {
            let q = corners[(at + 1) % 4];
            let (wp, wq) = (self.w(*p) - NEAR, self.w(q) - NEAR);
            if wp >= 0.0 {
                points.push(self.apply(*p));
            }
            if (wp >= 0.0) != (wq >= 0.0) {
                let t = wp / (wp - wq);
                let cut = Point::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t);
                points.push(self.apply(cut));
            }
        }
        bounding_box(points).unwrap_or_default()
    }

    /// The inverse, if the matrix is invertible and its entries are
    /// finite. The inverse of a matrix with a perspective is not visible
    /// ([`Matrix::apply_visible`]) exactly at the images of the points
    /// behind the eye.
    pub fn invert(&self) -> Option<Matrix> {
        let [x, y, one] = self.columns();
        if !self.is_affine() {
            let cross = |p: [f64; 3], q: [f64; 3]| {
                [
                    p[1] * q[2] - p[2] * q[1],
                    p[2] * q[0] - p[0] * q[2],
                    p[0] * q[1] - p[1] * q[0],
                ]
            };
            let rows = [cross(y, one), cross(one, x), cross(x, y)];
            let det: f64 = x.iter().zip(rows[0]).map(|(p, q)| p * q).sum();
            if !self.is_finite() || det.abs() < 1e-12 {
                return None;
            }
            let column = |c: usize| rows.map(|r| r[c] / det);
            let inv = Matrix::projective(column(0), column(1), column(2));
            return inv.is_finite().then_some(inv);
        }
        let ([a, b, _], [c, d, _], [e, f, _]) = (x, y, one);
        let det = a * d - b * c;
        if !self.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        let inv = Matrix::new(
            (d / det) as f32,
            (-b / det) as f32,
            (-c / det) as f32,
            (a / det) as f32,
            ((c * f - d * e) / det) as f32,
            ((b * e - a * f) / det) as f32,
        );
        inv.is_finite().then_some(inv)
    }

    /// True if the matrix only translates.
    pub fn is_translation(&self) -> bool {
        self.a == 1.0 && self.b == 0.0 && self.c == 0.0 && self.d == 1.0 && self.is_affine()
    }

    /// True if the matrix keeps axes parallel (no rotation or skew).
    pub fn keeps_axes(&self) -> bool {
        self.b.abs() < 1e-6 && self.c.abs() < 1e-6 && self.is_affine()
    }

    /// True if all entries are finite.
    pub fn is_finite(&self) -> bool {
        [
            self.a, self.b, self.c, self.d, self.e, self.f, self.g, self.h, self.i,
        ]
        .iter()
        .all(|v| v.is_finite())
    }

    /// The largest factor by which the matrix stretches a length: the
    /// largest singular value of its linear part. (With a perspective it
    /// depends on the place: [`Matrix::max_scale_in`].)
    pub fn max_scale(&self) -> f32 {
        let (a, b, c, d) = (
            f64::from(self.a),
            f64::from(self.b),
            f64::from(self.c),
            f64::from(self.d),
        );
        let s = a * a + b * b + c * c + d * d;
        let det = a * d - b * c;
        let root = (s * s - 4.0 * det * det).max(0.0).sqrt();
        f64::midpoint(s, root).sqrt() as f32
    }

    /// [`Matrix::max_scale`] around the points of `area`: the largest one
    /// at its visible corners.
    pub fn max_scale_in(&self, area: &Rect) -> f32 {
        if self.is_affine() {
            return self.max_scale();
        }
        let scale_at = |p: &Point| {
            // The derivative of the map at the point.
            let (w, q) = (self.w(*p), self.apply(*p));
            Matrix::new(
                (self.a - self.g * q.x) / w,
                (self.b - self.g * q.y) / w,
                (self.c - self.h * q.x) / w,
                (self.d - self.h * q.y) / w,
                0.0,
                0.0,
            )
            .max_scale()
        };
        let corners = area.corners();
        let seen = corners.iter().filter(|p| self.w(**p) > 0.0);
        let largest = seen.map(scale_at).fold(0.0, f32::max);
        // A part near the eye would need a layer without bound.
        largest.min(16.0)
    }
}

/// `v` as a coordinate: infinite and NaN values are 0.
fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// The smallest rectangle around `points`; `None` without a point.
fn bounding_box(points: impl IntoIterator<Item = Point>) -> Option<Rect> {
    let mut points = points.into_iter();
    let first = points.next()?;
    let (low, high) = points.fold((first, first), |(low, high), p| {
        (
            Point::new(low.x.min(p.x), low.y.min(p.y)),
            Point::new(high.x.max(p.x), high.y.max(p.y)),
        )
    });
    Some(Rect::new(low.x, low.y, high.x - low.x, high.y - low.y))
}

/// Widths of the four edges of a box (margins, borders or padding).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Edges {
    /// Top.
    pub top: f32,
    /// Right.
    pub right: f32,
    /// Bottom.
    pub bottom: f32,
    /// Left.
    pub left: f32,
}

impl Edges {
    /// All edges zero.
    pub const ZERO: Edges = Edges::new(0.0, 0.0, 0.0, 0.0);

    /// Creates edges.
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Edges {
            top,
            right,
            bottom,
            left,
        }
    }

    /// The widths as `[top, right, bottom, left]`.
    pub fn sides(&self) -> [f32; 4] {
        [self.top, self.right, self.bottom, self.left]
    }

    /// Left + right.
    pub fn horizontal(&self) -> f32 {
        self.left + self.right
    }

    /// Top + bottom.
    pub fn vertical(&self) -> f32 {
        self.top + self.bottom
    }
}

impl Add for Edges {
    type Output = Edges;
    fn add(self, o: Edges) -> Edges {
        Edges::new(
            self.top + o.top,
            self.right + o.right,
            self.bottom + o.bottom,
            self.left + o.left,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_ops() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        let b = Rect::new(5.0, 5.0, 10.0, 10.0);
        assert_eq!(a.union(&b), Rect::new(0.0, 0.0, 15.0, 15.0));
        assert_eq!(a.intersection(&b), Some(Rect::new(5.0, 5.0, 5.0, 5.0)));
        assert_eq!(a.intersection(&Rect::new(20.0, 0.0, 1.0, 1.0)), None);
        assert!(a.contains(Point::new(0.0, 9.9)));
        assert!(!a.contains(Point::new(10.0, 0.0)));
        let e = Edges::new(1.0, 2.0, 3.0, 4.0);
        assert_eq!(a.inset(&e), Rect::new(4.0, 1.0, 4.0, 6.0));
        // Insets larger than the rectangle give zero size.
        let all = Edges::new(6.0, 6.0, 6.0, 6.0);
        assert_eq!(a.inset(&all), Rect::new(6.0, 6.0, 0.0, 0.0));
    }

    #[test]
    fn matrix_ops() {
        let rotate = Matrix::new(0.0, 1.0, -1.0, 0.0, 0.0, 0.0); // 90° clockwise
        let t = Matrix::translate(10.0, 0.0);
        // Translate first, then rotate.
        let m = rotate.multiply(&t);
        assert_eq!(m.apply(Point::new(0.0, 0.0)), Point::new(0.0, 10.0));
        let inv = m.invert().expect("invertible");
        assert_eq!(inv.apply(Point::new(0.0, 10.0)), Point::new(0.0, 0.0));
        assert_eq!(
            rotate.map_rect(&Rect::new(0.0, 0.0, 10.0, 20.0)),
            Rect::new(-20.0, 0.0, 20.0, 10.0)
        );
        assert!(Matrix::new(0.0, 0.0, 0.0, 0.0, 1.0, 1.0).invert().is_none());
        assert!(
            Matrix::new(f32::INFINITY, 0.0, 0.0, 1.0, 0.0, 0.0)
                .invert()
                .is_none()
        );
        assert!((Matrix::new(2.0, 0.0, 0.0, 0.5, 0.0, 0.0).max_scale() - 2.0).abs() < 1e-6);
        assert!((rotate.max_scale() - 1.0).abs() < 1e-6);
        assert!(t.is_translation() && !rotate.is_translation());
    }

    /// `rotateY(80deg)` 50 px in front of the eye: a part is behind it.
    #[test]
    fn projective_maps() {
        let (sin, cos) = 80f64.to_radians().sin_cos();
        let m = Matrix::projective([cos, 0.0, sin / 50.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let r = Rect::new(-100.0, -10.0, 200.0, 20.0);
        // w is 1 + x * 0.0197: the left half of the box is not visible.
        assert_eq!(m.apply_visible(Point::new(-60.0, 0.0)), None);
        let p = m.apply_visible(Point::new(100.0, 10.0)).expect("visible");
        assert!(
            (p.x - 5.848).abs() < 0.01 && (p.y - 3.367).abs() < 0.01,
            "{p:?}"
        );
        let inverse = m.invert().expect("invertible");
        let back = inverse.apply_visible(p).expect("in front of the eye");
        assert!((back.x - 100.0).abs() < 0.01 && (back.y - 10.0).abs() < 0.01);
        // The image of a point behind the eye.
        assert_eq!(inverse.apply_visible(m.apply(Point::new(-60.0, 0.0))), None);
        let seen = m.map_visible(&r);
        assert!((seen.right() - p.x).abs() < 0.01 && seen.x < -1000.0);
        assert!(m.max_scale_in(&r) <= 16.0);
        assert_eq!(
            m.map_visible(&Rect::new(-100.0, 0.0, 20.0, 5.0)),
            Rect::default()
        );
        // A corner on the eye plane (w = 0) goes far away on the side of its
        // sign, not to the page origin.
        let flat = Matrix::projective([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.01, 0.0, 0.0]);
        let on_plane = Rect::new(0.0, 5.0, 100.0, 10.0);
        let bounds = flat.map_rect(&on_plane);
        assert!(bounds.right() > 1e6 || bounds.x < -1e6, "{bounds:?}");
        let corner = flat.apply(Point::new(0.0, 5.0));
        assert!(corner.x.abs() > 1e6 || corner.y.abs() > 1e6, "{corner:?}");
        // Affine again: a scale from a constant w.
        let near = Matrix::projective([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.5]);
        assert_eq!(near, Matrix::new(2.0, 0.0, 0.0, 2.0, 0.0, 0.0));
        assert!(!m.is_translation() && !m.multiply(&near).is_affine());
    }
}
