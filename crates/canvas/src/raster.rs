//! The coverage of the pixels by a filled path: the shape of `fill()` and
//! `clip()` (HTML "fill", "clip"; the fill rules of
//! <https://html.spec.whatwg.org/multipage/canvas.html#dom-context-2d-fill>),
//! and the point test of `isPointInPath()`.
//!
//! The rasterizer samples 16 sub-scanlines per pixel row, at their centers.
//! A sub-scanline's crossings with the path's edges are exact; its winding
//! number (non-zero or even-odd) gives the covered spans, and the exact
//! fraction of each pixel that a span covers is added. A pixel's coverage is
//! the mean over the 16 lines, `round(mean * 255)`. For a polygon without
//! overlaps this is the exact area to within the vertical sampling; where
//! subpaths overlap the winding rule is exact along the line, so partial
//! pixels there are right too (Chromium's rasterizer samples both ways).
//! Measured against Chromium 148: a rectangle's edges and a triangle's
//! diagonal are equal (`path-rect-fill`, `path-lines-and-close`: coverage
//! 0.5 gives 128, 0.25 gives 64, 0.75 gives 191); curves differ by the
//! polygon of `path` (up to 81 levels at an edge pixel of a circle of radius
//! 3.5, most below 55, ADR 0051 section 10).

use crate::coverage::Coverage;
use crate::path::{Path, Pt};

/// Sub-scanlines per pixel row.
const SUB: i64 = 16;

/// `fill()`'s and `clip()`'s fill rule.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FillRule {
    /// `nonzero` (the default).
    #[default]
    NonZero,
    /// `evenodd`.
    EvenOdd,
}

impl FillRule {
    /// The rule of a name; `None` for another string (case matters).
    pub fn from_name(name: &str) -> Option<FillRule> {
        match name {
            "nonzero" => Some(FillRule::NonZero),
            "evenodd" => Some(FillRule::EvenOdd),
            _ => None,
        }
    }

    fn inside(self, winding: i32) -> bool {
        match self {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding & 1 != 0,
        }
    }
}

/// An edge of the path with `y0 < y1`.
struct Edge {
    /// The first and last sub-scanline (global index, exclusive end) that
    /// the edge crosses.
    first: i64,
    last: i64,
    /// The x at `y0`, the slope `dx / dy`, the `y0`, and the direction of
    /// the original edge (+1 downward).
    x0: f64,
    y0: f64,
    slope: f64,
    dir: i32,
}

/// The bytes of one edge: a path of `n` points makes at most `n` edges.
pub(crate) const EDGE_BYTES: usize = size_of::<Edge>();

/// The rows `rows` (top, bottom: exclusive) and columns `cols` of the bitmap
/// that the rasterizer covers.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub(crate) x0: u32,
    pub(crate) y0: u32,
    pub(crate) x1: u32,
    pub(crate) y1: u32,
}

/// The edges of the path inside the region's rows, and the work they cost.
pub(crate) struct Edges {
    edges: Vec<Edge>,
    /// The extent of the path inside the region (exclusive ends).
    pub(crate) bounds: Option<(u32, u32, u32, u32)>,
}

impl Edges {
    /// The edges of the closed polygons of `path` that cross the region's
    /// rows. Subpaths are closed implicitly.
    pub(crate) fn new(path: &Path, region: Region) -> Edges {
        let top = i64::from(region.y0) * SUB;
        let bottom = i64::from(region.y1) * SUB;
        // At most one edge per point: the caller charges `path.len()` edges
        // to the memory budget, and the vector never grows past that.
        let mut edges = Vec::with_capacity(path.len());
        let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY);
        for sub in path.subpaths() {
            let points = &sub.points;
            if points.len() < 2 {
                continue;
            }
            let Some(&last) = points.last() else {
                continue;
            };
            let mut prev = last;
            for &p in points {
                add_edge(&mut edges, prev, p, (top, bottom));
                min_x = min_x.min(p.0);
                max_x = max_x.max(p.0);
                min_y = min_y.min(p.1);
                max_y = max_y.max(p.1);
                prev = p;
            }
        }
        let bounds = bounds_of(
            (min_x, max_x, min_y, max_y),
            region,
            !edges.is_empty() && max_x > min_x,
        );
        Edges { edges, bounds }
    }

    /// The work of the rasterization in pixels: the bounds' pixels plus the
    /// edges' crossings of the sub-scanlines (measured in a release build: a
    /// crossing takes 10 to 15 ns with the sort of the active edges, about 4
    /// times a solid pixel's 3 ns; 1,000 edges across 300 rows take 75 ms).
    pub(crate) fn cost(&self) -> u64 {
        let Some((x0, y0, x1, y1)) = self.bounds else {
            return 0;
        };
        let pixels = u64::from(x1 - x0) * u64::from(y1 - y0);
        let crossings: u64 = self
            .edges
            .iter()
            .map(|e| u64::try_from(e.last - e.first).unwrap_or(0))
            .sum();
        pixels.saturating_add(crossings.saturating_mul(4))
    }

    /// The coverage of the pixels inside the bounds.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn rasterize(mut self, rule: FillRule) -> Option<Coverage> {
        let (bx0, by0, bx1, by1) = self.bounds?;
        let (width, height) = ((bx1 - bx0) as usize, (by1 - by0) as usize);
        let mut data = vec![0u8; width * height];
        self.edges.sort_by_key(|e| e.first);
        let mut next = 0;
        let mut active: Vec<usize> = Vec::new();
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        let mut acc = vec![0f32; width + 2];
        let mut diff = vec![0f32; width + 2];
        let (left, right) = (f64::from(bx0), f64::from(bx1));
        for row in by0..by1 {
            acc.fill(0.0);
            diff.fill(0.0);
            let mut touched = false;
            for j in 0..SUB {
                let k = i64::from(row) * SUB + j;
                while let Some(e) = self.edges.get(next)
                    && e.first <= k
                {
                    active.push(next);
                    next += 1;
                }
                active.retain(|&i| self.edges.get(i).is_some_and(|e| e.last > k));
                if active.is_empty() {
                    continue;
                }
                let sy = (k as f64 + 0.5) / SUB as f64;
                crossings.clear();
                for &i in &active {
                    if let Some(e) = self.edges.get(i) {
                        crossings.push((e.x0 + (sy - e.y0) * e.slope, e.dir));
                    }
                }
                crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                let mut prev = 0.0;
                for &(x, dir) in &crossings {
                    if rule.inside(winding) {
                        touched |= add_span(&mut acc, &mut diff, prev, x, left, right);
                    }
                    winding += dir;
                    prev = x;
                }
            }
            if !touched {
                continue;
            }
            let line = &mut data[(row - by0) as usize * width..][..width];
            let mut run = 0f32;
            for (i, out) in line.iter_mut().enumerate() {
                run += diff[i];
                let mean = (acc[i] + run) * (255.0 / SUB as f32);
                *out = (mean + 0.5 + 1e-3).floor().clamp(0.0, 255.0) as u8;
            }
        }
        Some(Coverage::new(bx0, by0, width as u32, height as u32, data))
    }
}

/// The edges `(lo_x, hi_x, lo_y, hi_y)` of a path that is one axis-aligned
/// rectangle (what `rect()` makes) with an area, or `None`.
fn one_rect(path: &Path) -> Option<(f64, f64, f64, f64)> {
    let [rect, lone] = path.subpaths() else {
        return None;
    };
    let [a, b, c, d] = rect.points[..] else {
        return None;
    };
    if !rect.closed || lone.points.len() != 1 {
        return None;
    }
    let axis_aligned = (a.1 == b.1 && b.0 == c.0 && c.1 == d.1 && d.0 == a.0)
        || (a.0 == b.0 && b.1 == c.1 && c.0 == d.0 && d.1 == a.1);
    if !axis_aligned {
        return None;
    }
    let edges = (a.0.min(c.0), a.0.max(c.0), a.1.min(c.1), a.1.max(c.1));
    (edges.1 > edges.0 && edges.3 > edges.2).then_some(edges)
}

/// The edges of a path that is one axis-aligned rectangle on whole pixels:
/// it fills and clips as a rectangle of whole pixels, with no coverage map.
pub(crate) fn whole_rect(path: &Path) -> Option<(f64, f64, f64, f64)> {
    let edges @ (lo_x, hi_x, lo_y, hi_y) = one_rect(path)?;
    [lo_x, hi_x, lo_y, hi_y]
        .iter()
        .all(|v| v.fract() == 0.0)
        .then_some(edges)
}

/// The coverage of a path that is at most one axis-aligned rectangle.
#[derive(Debug)]
pub(crate) enum RectCoverage {
    /// The path is not one rectangle.
    NotARect,
    /// Nothing of the rectangle is inside the region.
    Nothing,
    /// The coverage of the rectangle's pixels.
    Map(Coverage),
}

/// The coverage of a path that is one axis-aligned rectangle, from the exact
/// area of each pixel. The same values as [`Edges::rasterize`] where its
/// sampling is exact (edges on sixteenths), without the sub-scanlines.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn rect_coverage(path: &Path, region: Region) -> RectCoverage {
    let Some((lo_x, hi_x, lo_y, hi_y)) = one_rect(path) else {
        return RectCoverage::NotARect;
    };
    let x0 = lo_x.floor().max(f64::from(region.x0));
    let x1 = hi_x.ceil().min(f64::from(region.x1));
    let y0 = lo_y.floor().max(f64::from(region.y0));
    let y1 = hi_y.ceil().min(f64::from(region.y1));
    if !(x1 > x0 && y1 > y0) {
        return RectCoverage::Nothing;
    }
    let overlap = |lo: f64, hi: f64, i: f64| ((hi.min(i + 1.0)) - lo.max(i)).clamp(0.0, 1.0);
    let columns: Vec<f64> = (x0 as u32..x1 as u32)
        .map(|x| overlap(lo_x, hi_x, f64::from(x)))
        .collect();
    let mut data = Vec::with_capacity(columns.len() * (y1 - y0) as usize);
    for y in y0 as u32..y1 as u32 {
        let fy = overlap(lo_y, hi_y, f64::from(y));
        data.extend(
            columns
                .iter()
                .map(|fx| (fx * fy * 255.0 + 0.5 + 1e-3).floor().clamp(0.0, 255.0) as u8),
        );
    }
    RectCoverage::Map(Coverage::new(
        x0 as u32,
        y0 as u32,
        x1 as u32 - x0 as u32,
        y1 as u32 - y0 as u32,
        data,
    ))
}

/// Adds the edge from `a` to `b` if it crosses a sub-scanline of
/// `(top, bottom)`.
#[allow(clippy::cast_possible_truncation)]
fn add_edge(edges: &mut Vec<Edge>, a: Pt, b: Pt, (top, bottom): (i64, i64)) {
    if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
        return;
    }
    if a.1 == b.1 {
        return;
    }
    let (upper, lower, dir) = if a.1 < b.1 { (a, b, 1) } else { (b, a, -1) };
    // The sub-scanlines whose centers are in [upper.1, lower.1).
    let sub = SUB as f64;
    let first = (upper.1 * sub - 0.5).ceil().clamp(-1e15, 1e15) as i64;
    let last = (lower.1 * sub - 0.5).ceil().clamp(-1e15, 1e15) as i64;
    let (first, last) = (first.max(top), last.min(bottom));
    if first >= last {
        return;
    }
    // An edge so flat or so long that its slope overflows (an edge of 1e308
    // px over 1e-13 px) has no crossing x that can be computed (`0 * inf` is
    // NaN): skip it. Only a hostile path has such an edge.
    let slope = (lower.0 - upper.0) / (lower.1 - upper.1);
    if !slope.is_finite() {
        return;
    }
    edges.push(Edge {
        first,
        last,
        x0: upper.0,
        y0: upper.1,
        slope,
        dir,
    });
}

/// The pixel bounds of the extent, clipped to the region.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn bounds_of(
    (min_x, max_x, min_y, max_y): (f64, f64, f64, f64),
    region: Region,
    any: bool,
) -> Option<(u32, u32, u32, u32)> {
    if !any {
        return None;
    }
    let x0 = min_x.floor().max(f64::from(region.x0));
    let x1 = max_x.ceil().min(f64::from(region.x1));
    let y0 = min_y.floor().max(f64::from(region.y0));
    let y1 = max_y.ceil().min(f64::from(region.y1));
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((x0 as u32, y0 as u32, x1 as u32, y1 as u32))
}

/// Adds the span `[a, b)` (clamped to `[left, right]`) to the row's
/// accumulators; true if it covers something.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn add_span(acc: &mut [f32], diff: &mut [f32], a: f64, b: f64, left: f64, right: f64) -> bool {
    let a = a.max(left) - left;
    let b = b.min(right) - left;
    if b <= a {
        return false;
    }
    let (ia, ib) = (a.floor() as usize, b.floor() as usize);
    if ia == ib {
        if let Some(v) = acc.get_mut(ia) {
            *v += (b - a) as f32;
        }
        return true;
    }
    if let Some(v) = acc.get_mut(ia) {
        *v += (ia as f64 + 1.0 - a) as f32;
    }
    if let Some(v) = acc.get_mut(ib) {
        *v += (b - ib as f64) as f32;
    }
    if let Some(v) = diff.get_mut(ia + 1) {
        *v += 1.0;
    }
    if let Some(v) = diff.get_mut(ib) {
        *v -= 1.0;
    }
    true
}

/// True if all `points` lie on one line.
fn is_flat(points: &[Pt]) -> bool {
    let Some(&a) = points.first() else {
        return true;
    };
    let Some(&b) = points.iter().find(|p| **p != a) else {
        return true;
    };
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let scale = dx.abs().max(dy.abs());
    points
        .iter()
        .all(|p| ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() <= 1e-9 * scale * scale.max(1.0))
}

/// True if the point `(x, y)` is inside the path under `rule`, or on its
/// boundary (HTML `isPointInPath`: "points on the boundary are inside").
/// Subpaths are closed implicitly.
pub(crate) fn contains(path: &Path, (x, y): Pt, rule: FillRule) -> bool {
    let mut winding = 0i32;
    for sub in path.subpaths() {
        let points = &sub.points;
        if points.len() < 2 {
            continue;
        }
        // A subpath without area (a line, a point) contains only its
        // vertices (Chromium, measured: the end of a line is inside, the
        // middle of the line is not, and a point of one place is not).
        if is_flat(points) {
            let moves = points.iter().any(|p| *p != points[0]);
            if moves && points.contains(&(x, y)) {
                return true;
            }
            continue;
        }
        let Some(&last) = points.last() else {
            continue;
        };
        let mut prev = last;
        for &p in points {
            if on_segment(prev, p, (x, y)) {
                return true;
            }
            // A crossing of the ray to +x.
            if (prev.1 <= y) != (p.1 <= y) {
                let t = (y - prev.1) / (p.1 - prev.1);
                if prev.0 + t * (p.0 - prev.0) > x {
                    winding += if p.1 > prev.1 { 1 } else { -1 };
                }
            }
            prev = p;
        }
    }
    rule.inside(winding)
}

/// True if `p` is on the segment from `a` to `b`.
fn on_segment(a: Pt, b: Pt, p: Pt) -> bool {
    let cross = (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    cross == 0.0
        && p.0 >= a.0.min(b.0)
        && p.0 <= a.0.max(b.0)
        && p.1 >= a.1.min(b.1)
        && p.1 <= a.1.max(b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(path: &mut Path, x: f64, y: f64, w: f64, h: f64) {
        path.rect([(x, y), (x + w, y), (x + w, y + h), (x, y + h)]);
    }

    fn cover(path: &Path, rule: FillRule, size: u32) -> Option<Coverage> {
        let region = Region {
            x0: 0,
            y0: 0,
            x1: size,
            y1: size,
        };
        Edges::new(path, region).rasterize(rule)
    }

    #[allow(clippy::ref_option)]
    fn at(c: &Option<Coverage>, x: u32, y: u32) -> u8 {
        c.as_ref().map_or(0, |c| c.at(x, y))
    }

    #[test]
    fn fractional_rectangles_round_their_area_to_255() {
        let mut path = Path::default();
        rect(&mut path, 1.5, 1.5, 3.0, 3.0);
        let c = cover(&path, FillRule::NonZero, 8);
        assert_eq!(at(&c, 1, 1), 64);
        assert_eq!(at(&c, 2, 1), 128);
        assert_eq!(at(&c, 1, 2), 128);
        assert_eq!(at(&c, 2, 2), 255);
        assert_eq!(at(&c, 4, 4), 64);
        assert_eq!(at(&c, 5, 5), 0);
        let mut path = Path::default();
        rect(&mut path, 1.25, 1.25, 3.0, 3.0);
        let c = cover(&path, FillRule::NonZero, 8);
        assert_eq!(at(&c, 1, 1), 143);
        assert_eq!(at(&c, 2, 1), 191);
        assert_eq!(at(&c, 4, 1), 48);
        assert_eq!(at(&c, 4, 4), 16);
    }

    #[test]
    fn the_rectangle_shortcut_equals_the_sub_scanlines() {
        let region = Region {
            x0: 0,
            y0: 0,
            x1: 16,
            y1: 16,
        };
        for (x, y, w, h) in [
            (1.5, 1.5, 3.0, 3.0),
            (1.25, 2.75, 5.5, 4.25),
            (0.0, 0.0, 16.0, 16.0),
            (-3.0, 4.0, 30.0, 1.0),
            (2.1, 3.3, 4.7, 5.9),
        ] {
            let mut path = Path::default();
            rect(&mut path, x, y, w, h);
            let RectCoverage::Map(fast) = rect_coverage(&path, region) else {
                panic!("one rectangle");
            };
            let slow = Edges::new(&path, region).rasterize(FillRule::NonZero);
            for py in 0..16 {
                for px in 0..16 {
                    let a = i32::from(fast.at(px, py));
                    let b = i32::from(slow.as_ref().map_or(0, |c| c.at(px, py)));
                    // Sixteenths along y: exact for edges on them.
                    assert!((a - b).abs() <= 16, "{x} {y} {w} {h}: {px},{py}: {a} {b}");
                    if (x * 16.0).fract() == 0.0
                        && (y * 16.0).fract() == 0.0
                        && (h * 16.0).fract() == 0.0
                    {
                        assert_eq!(a, b, "{x} {y} {w} {h}: {px},{py}");
                    }
                }
            }
        }
        // Two rectangles, a rotated one and an empty one are not the shortcut.
        let mut path = Path::default();
        rect(&mut path, 1.0, 1.0, 2.0, 2.0);
        rect(&mut path, 5.0, 5.0, 2.0, 2.0);
        assert!(matches!(
            rect_coverage(&path, region),
            RectCoverage::NotARect
        ));
        let mut path = Path::default();
        path.rect([(2.0, 1.0), (5.0, 2.0), (4.0, 5.0), (1.0, 4.0)]);
        assert!(matches!(
            rect_coverage(&path, region),
            RectCoverage::NotARect
        ));
        let mut path = Path::default();
        rect(&mut path, 40.0, 1.0, 2.0, 2.0);
        assert!(matches!(
            rect_coverage(&path, region),
            RectCoverage::Nothing
        ));
    }

    #[test]
    fn the_fill_rules_differ_in_the_overlap() {
        let mut path = Path::default();
        rect(&mut path, 1.0, 1.0, 4.0, 4.0);
        rect(&mut path, 3.0, 3.0, 4.0, 4.0);
        let nonzero = cover(&path, FillRule::NonZero, 8);
        let evenodd = cover(&path, FillRule::EvenOdd, 8);
        assert_eq!(at(&nonzero, 3, 3), 255);
        assert_eq!(at(&evenodd, 3, 3), 0);
        assert_eq!(at(&evenodd, 1, 1), 255);
        assert_eq!(at(&evenodd, 6, 6), 255);
    }

    #[test]
    fn opposite_windings_cut_a_hole() {
        let mut path = Path::default();
        rect(&mut path, 1.0, 1.0, 8.0, 8.0);
        // The inner square runs the other way.
        path.rect([(3.0, 3.0), (3.0, 7.0), (7.0, 7.0), (7.0, 3.0)]);
        let c = cover(&path, FillRule::NonZero, 10);
        assert_eq!(at(&c, 2, 2), 255);
        assert_eq!(at(&c, 4, 4), 0);
    }

    #[test]
    fn a_diagonal_covers_half_of_its_pixels() {
        let mut path = Path::default();
        path.move_to((2.0, 2.0));
        path.line_to((10.0, 2.0));
        path.line_to((2.0, 10.0));
        let c = cover(&path, FillRule::NonZero, 12);
        assert_eq!(at(&c, 2, 2), 255);
        assert_eq!(at(&c, 9, 2), 128);
        assert_eq!(at(&c, 5, 5), 255);
        assert_eq!(at(&c, 6, 5), 128);
        assert_eq!(at(&c, 7, 5), 0);
    }

    #[test]
    fn a_huge_path_is_bounded_by_the_region() {
        let mut path = Path::default();
        path.move_to((-1e6, -1e6));
        path.line_to((1e6, -1e6));
        path.line_to((0.0, 1e6));
        let c = cover(&path, FillRule::NonZero, 16);
        assert_eq!(at(&c, 0, 0), 255);
        assert_eq!(at(&c, 15, 15), 255);
    }

    #[test]
    fn points_in_a_path() {
        let mut path = Path::default();
        rect(&mut path, 2.0, 2.0, 4.0, 4.0);
        assert!(contains(&path, (3.0, 3.0), FillRule::NonZero));
        assert!(contains(&path, (2.0, 2.0), FillRule::NonZero));
        assert!(!contains(&path, (1.5, 3.0), FillRule::NonZero));
        rect(&mut path, 3.0, 3.0, 1.0, 1.0);
        assert!(!contains(&path, (3.5, 3.5), FillRule::EvenOdd));
        assert!(contains(&path, (3.5, 3.5), FillRule::NonZero));
    }
}
