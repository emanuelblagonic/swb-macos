//! The coverage of the pixels by a filled rectangle: per axis for a
//! rectangle that the transform keeps axis-aligned, and the exact area of
//! each pixel inside the transformed rectangle otherwise (Chromium's
//! anti-aliasing of rotated edges differs from it by up to about 30 levels,
//! tiny-skia's by up to about 100, measured on `transform-fill-rect`).
//!
//! Chromium's rule for an axis-aligned rectangle (measured, cases
//! `fillrect-fractional`, `fillrect-outside` and
//! `fillrect-fractional-opaque-on-white`; ADR 0051 section 4): the
//! rectangle is first clipped to the bitmap. Along each axis, a pixel that
//! only one edge cuts has the coverage `floor(f * 256)` (at most 255) of its
//! covered fraction `f`; a pixel that both edges cut has `floor(f * 256) -
//! 1`; the other pixels 255. A pixel's coverage is the product of its column's
//! and its row's, divided by 255 and truncated.

#![allow(
    clippy::many_single_char_names,
    reason = "the names of the standard: x, y, w, h; m for the matrix"
)]

use crate::Matrix;

/// The coverage along one axis of a span from `lo` to `hi` (device px,
/// `lo < hi`), clipped to `0..size`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Axis {
    /// The first pixel.
    pub(crate) first: u32,
    /// The last pixel (inclusive).
    pub(crate) last: u32,
    first_coverage: u8,
    last_coverage: u8,
}

/// `floor(f * 256)`, at most 255.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn fraction(f: f64) -> u8 {
    (f * 256.0).floor().clamp(0.0, 255.0) as u8
}

impl Axis {
    /// The axis of the span, or `None` if nothing of it is inside the
    /// bitmap.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn new(lo: f64, hi: f64, size: u32) -> Option<Axis> {
        // `f64::max` and `min` ignore a NaN: it would cover the whole axis.
        if lo.is_nan() || hi.is_nan() {
            return None;
        }
        let lo = lo.max(0.0);
        let hi = hi.min(f64::from(size));
        if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        let first = lo.floor();
        let last = hi.ceil() - 1.0;
        let (first_coverage, last_coverage) = if first >= last {
            let c = ((hi - lo) * 256.0).floor() - 1.0;
            let c = c.clamp(0.0, 255.0) as u8;
            (c, c)
        } else {
            let first_coverage = if lo == first {
                255
            } else {
                fraction(first + 1.0 - lo)
            };
            let last_coverage = if hi == last + 1.0 {
                255
            } else {
                fraction(hi - last)
            };
            (first_coverage, last_coverage)
        };
        Some(Axis {
            first: first as u32,
            last: last.max(first) as u32,
            first_coverage,
            last_coverage,
        })
    }

    /// The span of whole pixels from `lo` to `hi`, both rounded half up
    /// (`clearRect`), clipped to `0..size`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn rounded(lo: f64, hi: f64, size: u32) -> Option<Axis> {
        if lo.is_nan() || hi.is_nan() {
            return None;
        }
        let lo = (lo + 0.5).floor().max(0.0);
        let hi = (hi + 0.5).floor().min(f64::from(size));
        if hi <= lo {
            return None;
        }
        Some(Axis {
            first: lo as u32,
            last: (hi - 1.0) as u32,
            first_coverage: 255,
            last_coverage: 255,
        })
    }

    /// The coverage of pixel `i` (in `first..=last`).
    #[inline]
    pub(crate) fn at(&self, i: u32) -> u8 {
        if i == self.first {
            self.first_coverage
        } else if i == self.last {
            self.last_coverage
        } else {
            255
        }
    }

    /// The part of the span inside the pixels `lo..hi`, or `None` if there is
    /// none. The coverage of a pixel does not change, so a span of whole
    /// pixels stays whole.
    pub(crate) fn clamped(&self, lo: u32, hi: u32) -> Option<Axis> {
        let (first, last) = (self.first.max(lo), self.last.min(hi.checked_sub(1)?));
        (first <= last).then_some(Axis {
            first,
            last,
            ..*self
        })
    }

    /// True if every pixel of the span is fully covered.
    pub(crate) fn whole(&self) -> bool {
        self.first_coverage == 255 && self.last_coverage == 255
    }
}

/// The coverage of the pixels of a part of the bitmap, one byte per pixel.
#[derive(Debug)]
pub(crate) struct Coverage {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    data: Vec<u8>,
}

impl Coverage {
    /// The coverage `data` (`width * height` bytes, rows from the top) of
    /// the part of the bitmap whose top left pixel is `(left, top)`.
    pub(crate) fn new(left: u32, top: u32, width: u32, height: u32, data: Vec<u8>) -> Coverage {
        debug_assert_eq!(data.len() as u64, u64::from(width) * u64::from(height));
        Coverage {
            left,
            top,
            width,
            height,
            data,
        }
    }

    /// Lowers each partial coverage (1 to 254) by 1, as Chromium's fills of
    /// rectangles show it: a fill of a rectangle at x = 1.5 gives alpha 127
    /// at the half-covered edge (a clip gives 128), 0.25 gives 63, and
    /// `source-over` of a partial coverage `c` scales the source by `c + 1`.
    /// Only the rectangle shortcut uses it: sloped edges are exact.
    pub(crate) fn for_fill(&mut self) {
        for c in &mut self.data {
            if *c > 0 && *c < 255 {
                *c -= 1;
            }
        }
    }

    /// The coverage of the pixel `(x, y)` (0 outside the part).
    #[inline]
    pub(crate) fn at(&self, x: u32, y: u32) -> u8 {
        let (Some(mx), Some(my)) = (x.checked_sub(self.left), y.checked_sub(self.top)) else {
            return 0;
        };
        if mx >= self.width || my >= self.height {
            return 0;
        }
        let i = my as usize * self.width as usize + mx as usize;
        self.data.get(i).copied().unwrap_or(0)
    }

    /// The part's pixels: `(x0, y0, x1, y1)`, exclusive ends.
    pub(crate) fn bounds(&self) -> (u32, u32, u32, u32) {
        (
            self.left,
            self.top,
            self.left.saturating_add(self.width),
            self.top.saturating_add(self.height),
        )
    }

    /// The bytes that the coverage holds.
    pub(crate) fn bytes(&self) -> u64 {
        self.data.len() as u64
    }

    /// The bytes of the row `y` (in the part) from column `x0` to `x1`
    /// (exclusive), in the part's own coordinates; empty if outside.
    pub(crate) fn row(&self, y: u32) -> &[u8] {
        let Some(my) = y.checked_sub(self.top) else {
            return &[];
        };
        if my >= self.height {
            return &[];
        }
        let start = my as usize * self.width as usize;
        self.data
            .get(start..start + self.width as usize)
            .unwrap_or(&[])
    }

    /// The left edge of the part.
    pub(crate) fn left(&self) -> u32 {
        self.left
    }
}

/// The coverage of the pixels of a shape: an axis-aligned rectangle or a
/// coverage map over a part of the bitmap.
pub(crate) enum Shape {
    /// Nothing of the shape is inside the bitmap.
    Empty,
    /// An axis-aligned rectangle.
    Rect { x: Axis, y: Axis },
    /// Any other shape.
    Map(Coverage),
}

impl Shape {
    /// The coverage of the pixel `(x, y)`.
    #[inline]
    pub(crate) fn at(&self, x: u32, y: u32) -> u8 {
        match self {
            Shape::Empty => 0,
            Shape::Rect { x: ax, y: ay } => {
                if x < ax.first || x > ax.last || y < ay.first || y > ay.last {
                    return 0;
                }
                let c = u32::from(ax.at(x)) * u32::from(ay.at(y)) / 255;
                u8::try_from(c).unwrap_or(u8::MAX)
            }
            Shape::Map(map) => map.at(x, y),
        }
    }

    /// The rows and columns that the shape can cover: `(x0, y0, x1, y1)`,
    /// exclusive ends.
    pub(crate) fn bounds(&self) -> (u32, u32, u32, u32) {
        match self {
            Shape::Empty => (0, 0, 0, 0),
            Shape::Rect { x, y } => (x.first, y.first, x.last + 1, y.last + 1),
            Shape::Map(map) => map.bounds(),
        }
    }
}

/// The shape of the rectangle `(x, y, w, h)` (user space, `w` and `h`
/// positive) under `m` on a bitmap of `width` by `height`. `anti_alias`
/// false: whole pixels (the pixel centers inside), for `clearRect`.
pub(crate) fn rect_shape(
    rect: (f64, f64, f64, f64),
    m: &Matrix,
    (width, height): (u32, u32),
    anti_alias: bool,
) -> Shape {
    let (x, y, w, h) = rect;
    if nearly_keeps_axes(m) {
        let (x0, y0) = m.apply(x, y);
        let (x1, y1) = m.apply(x + w, y + h);
        // An overflow (`x + w`, a product with an infinity) can leave a NaN.
        if [x0, y0, x1, y1].iter().any(|v| v.is_nan()) {
            return Shape::Empty;
        }
        let (lo_x, hi_x) = (x0.min(x1), x0.max(x1));
        let (lo_y, hi_y) = (y0.min(y1), y0.max(y1));
        let axes = if anti_alias {
            Axis::new(lo_x, hi_x, width).zip(Axis::new(lo_y, hi_y, height))
        } else {
            Axis::rounded(lo_x, hi_x, width).zip(Axis::rounded(lo_y, hi_y, height))
        };
        return match axes {
            Some((x, y)) => Shape::Rect { x, y },
            None => Shape::Empty,
        };
    }
    let corners = [
        m.apply(x, y),
        m.apply(x + w, y),
        m.apply(x + w, y + h),
        m.apply(x, y + h),
    ];
    polygon_shape(&corners, (width, height), anti_alias).map_or(Shape::Empty, Shape::Map)
}

/// True if `m` keeps rectangles axis-aligned, up to a rotation or shear too
/// small to move a corner of the bitmap by a 256th of a pixel (`rotate(1e-9)`
/// fills whole pixels in Chromium).
fn nearly_keeps_axes(m: &Matrix) -> bool {
    if m.keeps_axes() {
        return true;
    }
    let tiny = |v: f64, of: f64| v.abs() <= of.abs() * 1e-7;
    (tiny(m.b, m.a) && tiny(m.c, m.d)) || (tiny(m.a, m.b) && tiny(m.d, m.c))
}

/// The part of the convex polygon `points` on the side of the line where
/// `inside` holds, with the crossing points of `cross` (Sutherland and
/// Hodgman).
fn clip(
    points: &[(f64, f64)],
    inside: impl Fn((f64, f64)) -> bool,
    cross: impl Fn((f64, f64), (f64, f64)) -> (f64, f64),
    out: &mut Vec<(f64, f64)>,
) {
    out.clear();
    let Some(&last) = points.last() else {
        return;
    };
    let mut prev = last;
    for &p in points {
        match (inside(prev), inside(p)) {
            (true, true) => out.push(p),
            (true, false) => out.push(cross(prev, p)),
            (false, true) => {
                out.push(cross(prev, p));
                out.push(p);
            }
            (false, false) => {}
        }
        prev = p;
    }
}

/// The point where the segment `a`-`b` crosses `x = at`.
fn cross_x(a: (f64, f64), b: (f64, f64), at: f64) -> (f64, f64) {
    let t = (at - a.0) / (b.0 - a.0);
    (at, a.1 + (b.1 - a.1) * t)
}

/// The point where the segment `a`-`b` crosses `y = at`.
fn cross_y(a: (f64, f64), b: (f64, f64), at: f64) -> (f64, f64) {
    let t = (at - a.1) / (b.1 - a.1);
    (a.0 + (b.0 - a.0) * t, at)
}

/// The area of a polygon (shoelace formula), positive.
fn area(points: &[(f64, f64)]) -> f64 {
    let Some(&last) = points.last() else {
        return 0.0;
    };
    let mut prev = last;
    let mut twice = 0.0;
    for &p in points {
        twice += prev.0 * p.1 - p.0 * prev.1;
        prev = p;
    }
    (twice / 2.0).abs()
}

/// The horizontal extent of the convex polygon `points` on the line
/// `y = at`, if the line meets it.
fn span_at(points: &[(f64, f64)], at: f64) -> Option<(f64, f64)> {
    let last = *points.last()?;
    let mut prev = last;
    let mut span: Option<(f64, f64)> = None;
    for &p in points {
        let (lo, hi) = if prev.1 <= p.1 { (prev, p) } else { (p, prev) };
        if lo.1 <= at && at <= hi.1 {
            let x = if hi.1 == lo.1 {
                lo.0.min(hi.0)
            } else {
                lo.0 + (hi.0 - lo.0) * (at - lo.1) / (hi.1 - lo.1)
            };
            let x_max = if hi.1 == lo.1 { lo.0.max(hi.0) } else { x };
            span = Some(span.map_or((x, x_max), |(a, b)| (a.min(x), b.max(x_max))));
        }
        prev = p;
    }
    span
}

/// True if `p` is inside the convex polygon `points` (either winding).
fn contains(points: &[(f64, f64)], p: (f64, f64)) -> bool {
    let Some(&last) = points.last() else {
        return false;
    };
    let mut prev = last;
    let (mut positive, mut negative) = (false, false);
    for &q in points {
        let side = (q.0 - prev.0) * (p.1 - prev.1) - (q.1 - prev.1) * (p.0 - prev.0);
        positive |= side > 0.0;
        negative |= side < 0.0;
        prev = q;
    }
    !(positive && negative)
}

/// The coverage of the convex polygon `corners` (device px): the exact
/// area of each pixel inside it as `floor(area * 256)` (at most 255), or
/// with `anti_alias` false 255 for the pixels whose centers are inside.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn polygon_shape(
    corners: &[(f64, f64)],
    (width, height): (u32, u32),
    anti_alias: bool,
) -> Option<Coverage> {
    let xs = corners.iter().map(|c| c.0);
    let ys = corners.iter().map(|c| c.1);
    let min_x = xs.clone().fold(f64::INFINITY, f64::min);
    let max_x = xs.fold(f64::NEG_INFINITY, f64::max);
    let min_y = ys.clone().fold(f64::INFINITY, f64::min);
    let max_y = ys.fold(f64::NEG_INFINITY, f64::max);
    if !(min_x.is_finite() && max_x.is_finite() && min_y.is_finite() && max_y.is_finite()) {
        return None;
    }
    let left = min_x.floor().max(0.0);
    let top = min_y.floor().max(0.0);
    let right = max_x.ceil().min(f64::from(width));
    let bottom = max_y.ceil().min(f64::from(height));
    if right <= left || bottom <= top {
        return None;
    }
    let (w, h) = ((right - left) as u32, (bottom - top) as u32);
    let mut data = vec![0u8; w as usize * h as usize];
    let (mut strip, mut half, mut cell) = (Vec::new(), Vec::new(), Vec::new());
    for row in 0..h {
        let y0 = top + f64::from(row);
        let y1 = y0 + 1.0;
        let line = &mut data[row as usize * w as usize..(row as usize + 1) * w as usize];
        if !anti_alias {
            for (col, out) in line.iter_mut().enumerate() {
                let center = (left + col as f64 + 0.5, y0 + 0.5);
                if contains(corners, center) {
                    *out = 255;
                }
            }
            continue;
        }
        clip(corners, |p| p.1 >= y0, |a, b| cross_y(a, b, y0), &mut half);
        clip(&half, |p| p.1 <= y1, |a, b| cross_y(a, b, y1), &mut strip);
        if strip.len() < 3 {
            continue;
        }
        let strip_left = strip.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let strip_right = strip.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        let first = (strip_left.floor() - left).max(0.0) as u32;
        let last = ((strip_right.ceil() - left) as u32).min(w);
        // The columns whose cells lie inside the polygon (a convex polygon
        // holds a cell if it holds its four corners) are covered fully.
        let inner = span_at(corners, y0)
            .zip(span_at(corners, y1))
            .map(|(a, b)| {
                let lo = (a.0.max(b.0) - left).ceil().max(0.0);
                let hi = (a.1.min(b.1) - left).floor().min(f64::from(w));
                (lo as u32, hi as u32)
            });
        // The inner columns are filled at once; the others are cut.
        let (lo, hi) = inner
            .map(|(lo, hi)| (lo.max(first), hi.min(last)))
            .filter(|(lo, hi)| lo < hi)
            .unwrap_or((last, last));
        if let Some(span) = line.get_mut(lo as usize..hi as usize) {
            span.fill(255);
        }
        for col in (first..lo).chain(hi..last) {
            let x0 = left + f64::from(col);
            let x1 = x0 + 1.0;
            clip(&strip, |p| p.0 >= x0, |a, b| cross_x(a, b, x0), &mut half);
            clip(&half, |p| p.0 <= x1, |a, b| cross_x(a, b, x1), &mut cell);
            let a = area(&cell);
            if let Some(out) = line.get_mut(col as usize) {
                // `floor(a * 256)` clamped to 0..=255: the cast truncates
                // (the floor of a number that is not negative) and
                // saturates, without the call of the library's `floor`.
                *out = (a * 256.0) as u8;
            }
        }
    }
    Some(Coverage {
        left: left as u32,
        top: top as u32,
        width: w,
        height: h,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(lo: f64, hi: f64) -> Vec<u8> {
        match Axis::new(lo, hi, 16) {
            None => Vec::new(),
            Some(a) => (a.first..=a.last).map(|i| a.at(i)).collect(),
        }
    }

    #[test]
    fn the_axis_coverage_follows_chromium() {
        assert_eq!(axis(0.5, 1.5), [128, 128]);
        assert_eq!(axis(0.0, 0.5), [127]);
        assert_eq!(axis(2.5, 3.0), [127]);
        assert_eq!(axis(0.1, 0.9), [203]);
        assert_eq!(axis(0.2, 0.4), [50]);
        assert_eq!(axis(1.25, 3.75), [192, 255, 192]);
        assert_eq!(axis(1.999, 3.999), [0, 255, 255]);
        assert_eq!(axis(15.5, 18.5), [127]);
        assert_eq!(axis(-0.5, 1.5), [255, 128]);
        assert_eq!(axis(4.0, 4.001), [0]);
        assert_eq!(axis(20.0, 25.0), Vec::<u8>::new());
        assert_eq!(axis(-1e9, 1e9).len(), 16);
    }

    #[test]
    fn rotated_rects_cover_their_area() {
        for angle in [0.3_f64, 0.785, 1.2, 2.0] {
            let m =
                Matrix::new(1.0, 0.0, 0.0, 1.0, 20.0, 20.0).then_before(&Matrix::rotation(angle));
            let shape = rect_shape((-6.0, -4.0, 12.0, 8.0), &m, (40, 40), true);
            assert!(matches!(shape, Shape::Map(_)));
            let (x0, y0, x1, y1) = shape.bounds();
            let mut sum = 0.0;
            for y in y0..y1 {
                for x in x0..x1 {
                    sum += f64::from(shape.at(x, y)) / 256.0;
                }
            }
            assert!((sum - 96.0).abs() < 1.0, "angle {angle}: area {sum}");
            assert_eq!(shape.at(20, 20), 255);
            assert_eq!(shape.at(0, 0), 0);
            // Whole pixels for clearRect: the centers inside.
            let whole = rect_shape((-6.0, -4.0, 12.0, 8.0), &m, (40, 40), false);
            let count = (0..40)
                .flat_map(|y| (0..40).map(move |x| (x, y)))
                .filter(|&(x, y)| whole.at(x, y) == 255)
                .count();
            assert!(
                (count as f64 - 96.0).abs() < 8.0,
                "angle {angle}: {count} pixels"
            );
        }
    }

    #[test]
    fn clear_rect_rounds_its_edges() {
        let a = Axis::rounded(1.5, 4.5, 16).unwrap();
        assert_eq!((a.first, a.last), (2, 4));
        let a = Axis::rounded(0.25, 0.75, 16).unwrap();
        assert_eq!((a.first, a.last), (0, 0));
        assert!(Axis::rounded(0.25, 0.4, 16).is_none());
    }
}
