//! The path members of the 2D context: `beginPath`, `moveTo`, `lineTo`,
//! `closePath`, `rect`, `arc`, `arcTo`, `ellipse`, `quadraticCurveTo`,
//! `bezierCurveTo`, `fill`, `clip` and `isPointInPath` (HTML "building
//! paths" and "drawing paths to the canvas",
//! <https://html.spec.whatwg.org/multipage/canvas.html#building-paths>).
//!
//! Each point is transformed by the matrix of its call and kept in device
//! space ([`crate::path`]). A non-finite argument makes the call do nothing
//! (also a transform that maps a point to a non-finite one), as does a
//! singular matrix (Chromium, measured). A negative radius is an
//! `IndexSizeError` for the bindings ([`NegativeRadius`]).
//!
//! The work of a path fill or clip is counted in the task's budget: the
//! points that it reads, the pixels of its bounds and the crossings of its
//! edges with the sub-scanlines ([`crate::raster::Edges::cost`]). One that
//! costs more than what is left is not drawn (a clip that is not made
//! clips everything).

use std::collections::HashSet;
use std::f64::consts::PI;
use std::rc::Rc;

use crate::GradientRef;
use crate::clip::{Clip, ClipRef};
use crate::coverage::{Axis, Coverage, Shape};
use crate::path::{self, Path, Pt};
use crate::raster::{self, Edges, FillRule, RectCoverage, Region};
use crate::{Canvas, Matrix};

/// The work of reading one point of the path in a fill or a clip, in solid
/// pixels (measured in a release build: the edge list of a 2 Mi point path
/// takes about 50 ms, 25 ns a point, 8 solid pixels at 3 ns).
const POINT_WORK: u64 = 8;

/// The work of making one point of a curve (cutting it, 15 to 25 ns), in
/// solid pixels. Without it a loop of huge arcs, which add up to 8,192 points
/// each, would run without the budget's end.
const CURVE_POINT_WORK: u64 = 8;

/// A path fill or clip that the task's work budget does not allow.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OverBudget;

/// The error of `arc`, `ellipse` and `arcTo` with a negative radius (the
/// bindings throw an `IndexSizeError`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NegativeRadius;

impl Canvas {
    /// The current matrix, or `None` if it is singular (path calls do
    /// nothing then).
    fn path_matrix(&self) -> Option<Matrix> {
        let m = self.state.transform;
        (!m.is_singular()).then_some(m)
    }

    /// The point `(x, y)` in device space, or `None` for a call that does
    /// nothing: a number that is not finite, a singular matrix, a result that
    /// is not finite.
    pub(crate) fn device(&self, x: f64, y: f64) -> Option<Pt> {
        if !(x.is_finite() && y.is_finite()) {
            return None;
        }
        let p = self.path_matrix()?.apply(x, y);
        (p.0.is_finite() && p.1.is_finite()).then_some(p)
    }

    /// The gradients that the drawing state and the saved states hold as
    /// fill or stroke style ([`GradientRef::id`]).
    pub fn gradient_ids(&self) -> HashSet<usize> {
        self.stack
            .iter()
            .chain(std::iter::once(&self.state))
            .flat_map(|s| [&s.fill.gradient, &s.stroke.gradient])
            .filter_map(|g| g.as_ref().map(GradientRef::id))
            .collect()
    }

    /// The patterns that the drawing state and the saved states hold
    /// ([`crate::PatternRef::id`]).
    pub fn pattern_ids(&self) -> HashSet<usize> {
        self.stack
            .iter()
            .chain(std::iter::once(&self.state))
            .flat_map(|s| [&s.fill.pattern, &s.stroke.pattern])
            .filter_map(|p| p.as_ref().map(crate::PatternRef::id))
            .collect()
    }

    /// Counts the work of the points that a curve call added to the path
    /// (see [`CURVE_POINT_WORK`]).
    fn charge_points(&self, before: usize) {
        let added = u64::try_from(self.path.len().saturating_sub(before)).unwrap_or(u64::MAX);
        let _ = self
            .budget
            .spend_work(added.saturating_mul(CURVE_POINT_WORK));
    }

    /// `beginPath()`.
    pub fn begin_path(&mut self) {
        self.path.clear();
    }

    /// `moveTo(x, y)`.
    pub fn move_to(&mut self, x: f64, y: f64) {
        if let Some(p) = self.device(x, y) {
            self.path.move_to(p);
        }
    }

    /// `lineTo(x, y)`.
    pub fn line_to(&mut self, x: f64, y: f64) {
        if let Some(p) = self.device(x, y) {
            self.path.line_to(p);
        }
    }

    /// `closePath()`.
    pub fn close_path(&mut self) {
        self.path.close();
    }

    /// `rect(x, y, w, h)`: a closed subpath of the four corners (a negative
    /// size runs the other way), then a new subpath at the first.
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let corners = [
            self.device(x, y),
            self.device(x + w, y),
            self.device(x + w, y + h),
            self.device(x, y + h),
        ];
        if let [Some(a), Some(b), Some(c), Some(d)] = corners {
            self.path.rect([a, b, c, d]);
        }
    }

    /// `quadraticCurveTo(cpx, cpy, x, y)`.
    pub fn quadratic_curve_to(&mut self, cpx: f64, cpy: f64, x: f64, y: f64) {
        if self.budget.exhausted() {
            return;
        }
        let before = self.path.len();
        if let (Some(c), Some(p)) = (self.device(cpx, cpy), self.device(x, y)) {
            self.path.ensure(c);
            self.path.quad_to(c, p);
        }
        self.charge_points(before);
    }

    /// `bezierCurveTo(cp1x, cp1y, cp2x, cp2y, x, y)`.
    pub fn bezier_curve_to(&mut self, cp1x: f64, cp1y: f64, cp2x: f64, cp2y: f64, x: f64, y: f64) {
        if self.budget.exhausted() {
            return;
        }
        let before = self.path.len();
        if let (Some(c1), Some(c2), Some(p)) = (
            self.device(cp1x, cp1y),
            self.device(cp2x, cp2y),
            self.device(x, y),
        ) {
            self.path.ensure(c1);
            self.path.cubic_to(c1, c2, p);
        }
        self.charge_points(before);
    }

    /// `arc(x, y, radius, startAngle, endAngle, counterclockwise)`.
    pub fn arc(
        &mut self,
        (x, y): (f64, f64),
        radius: f64,
        (start, end): (f64, f64),
        ccw: bool,
    ) -> Result<(), NegativeRadius> {
        self.ellipse((x, y), (radius, radius), 0.0, (start, end), ccw)
    }

    /// `ellipse(x, y, radiusX, radiusY, rotation, startAngle, endAngle,
    /// counterclockwise)`.
    pub fn ellipse(
        &mut self,
        (x, y): (f64, f64),
        (rx, ry): (f64, f64),
        rotation: f64,
        (start, end): (f64, f64),
        ccw: bool,
    ) -> Result<(), NegativeRadius> {
        let all = [x, y, rx, ry, rotation, start, end];
        if !all.iter().all(|v| v.is_finite()) {
            return Ok(());
        }
        if rx < 0.0 || ry < 0.0 {
            return Err(NegativeRadius);
        }
        if self.budget.exhausted() {
            return Ok(());
        }
        let before = self.path.len();
        if let Some(m) = self.path_matrix() {
            let sweep = path::sweep(start, end, ccw);
            self.path.arc(&m, (x, y), (rx, ry), rotation, start, sweep);
        }
        self.charge_points(before);
        Ok(())
    }

    /// `arcTo(x1, y1, x2, y2, radius)`: HTML's algorithm in user space.
    pub fn arc_to(
        &mut self,
        (x1, y1): (f64, f64),
        (x2, y2): (f64, f64),
        radius: f64,
    ) -> Result<(), NegativeRadius> {
        if ![x1, y1, x2, y2, radius].iter().all(|v| v.is_finite()) {
            return Ok(());
        }
        if radius < 0.0 {
            return Err(NegativeRadius);
        }
        // Like the other members: a task whose work is used up changes
        // nothing (checked before the path changes).
        if self.budget.exhausted() {
            return Ok(());
        }
        let (Some(m), Some(p1)) = (self.path_matrix(), self.device(x1, y1)) else {
            return Ok(());
        };
        self.path.ensure(p1);
        let Some(inverse) = m.inverse() else {
            return Ok(());
        };
        let Some(current) = self.path.current() else {
            return Ok(());
        };
        let (x0, y0) = inverse.apply(current.0, current.1);
        let straight = (x0, y0) == (x1, y1) || (x1, y1) == (x2, y2) || radius == 0.0;
        let (v1, v2) = ((x0 - x1, y0 - y1), (x2 - x1, y2 - y1));
        let (l1, l2) = (v1.0.hypot(v1.1), v2.0.hypot(v2.1));
        if straight || l1 == 0.0 || l2 == 0.0 {
            self.path.line_to(p1);
            return Ok(());
        }
        let (u1, u2) = ((v1.0 / l1, v1.1 / l1), (v2.0 / l2, v2.1 / l2));
        let cross = u1.0 * u2.1 - u1.1 * u2.0;
        let dot = u1.0 * u2.0 + u1.1 * u2.1;
        if cross == 0.0 || !cross.is_finite() {
            self.path.line_to(p1);
            return Ok(());
        }
        // The circle of `radius` that touches both lines: `d` from the
        // corner along each line to the tangent points, `c` to the center
        // along the bisector.
        let half_tan = ((1.0 - dot) / (1.0 + dot)).sqrt();
        let d = radius / half_tan;
        let bisector = (u1.0 + u2.0, u1.1 + u2.1);
        let bl = bisector.0.hypot(bisector.1);
        let c = radius / ((1.0 - dot) / 2.0).sqrt();
        let center = (x1 + bisector.0 / bl * c, y1 + bisector.1 / bl * c);
        let t1 = (x1 + u1.0 * d, y1 + u1.1 * d);
        let t2 = (x1 + u2.0 * d, y1 + u2.1 * d);
        let a1 = (t1.1 - center.1).atan2(t1.0 - center.0);
        let a2 = (t2.1 - center.1).atan2(t2.0 - center.0);
        let mut sweep = (a2 - a1) % (2.0 * PI);
        if sweep > PI {
            sweep -= 2.0 * PI;
        } else if sweep < -PI {
            sweep += 2.0 * PI;
        }
        if ![center.0, center.1, a1, sweep]
            .iter()
            .all(|v| v.is_finite())
        {
            self.path.line_to(p1);
            return Ok(());
        }
        let before = self.path.len();
        self.path.arc(&m, center, (radius, radius), 0.0, a1, sweep);
        self.charge_points(before);
        Ok(())
    }

    /// The part of the bitmap that a path draw can change: the bitmap inside
    /// the clip's bounds.
    pub(crate) fn path_region(&self) -> Region {
        let (x0, y0, x1, y1) = self.clip_bounds();
        Region { x0, y0, x1, y1 }
    }

    /// The coverage of the current path under `rule` (`Some(None)` if it
    /// covers nothing inside the clip's bounds), with the work counted in the
    /// task's budget; `None` if the task's work is used up or the cost does
    /// not fit in what is left (logged once). The flag is true if the path is
    /// one rectangle (its coverage is the exact area).
    fn path_coverage(&self, rule: FillRule) -> Result<(Option<Coverage>, bool), OverBudget> {
        self.coverage_of(&self.path, rule)
    }

    /// [`Canvas::path_coverage`] of any path in device space (the glyph
    /// outlines of text).
    pub(crate) fn coverage_of(
        &self,
        path: &Path,
        rule: FillRule,
    ) -> Result<(Option<Coverage>, bool), OverBudget> {
        // Building the edges of a point takes about 8 solid pixels' time.
        let points = u64::try_from(path.len()).unwrap_or(u64::MAX);
        if !self.budget.spend_work(points.saturating_mul(POINT_WORK)) {
            return Err(OverBudget);
        }
        let region = self.path_region();
        // One rectangle: its area, without the sub-scanlines.
        let coverage = match raster::rect_coverage(path, region) {
            RectCoverage::Nothing => None,
            RectCoverage::Map(coverage) => Some(coverage),
            RectCoverage::NotARect => {
                // The edge list is one edge per point at most: it counts in
                // the document's memory budget while it lives.
                let bytes = (path.len() as u64).saturating_mul(raster::EDGE_BYTES as u64);
                if !self.budget.reserve_bytes(bytes) {
                    self.budget
                        .note_skipped("a path fill or clip: the memory of the canvases is used up");
                    return Err(OverBudget);
                }
                let edges = Edges::new(path, region);
                let cost = edges.cost();
                let made = if cost > self.budget.work_left() {
                    self.budget.note_skipped("a path fill or clip");
                    Err(OverBudget)
                } else if self.budget.spend_work(cost) {
                    Ok((edges.rasterize(rule), false))
                } else {
                    Err(OverBudget)
                };
                self.budget.release_bytes(bytes);
                return made;
            }
        };
        let pixels = coverage.as_ref().map_or(0, |c| {
            let (x0, y0, x1, y1) = c.bounds();
            u64::from(x1 - x0) * u64::from(y1 - y0)
        });
        if self.budget.spend_work(pixels) {
            Ok((coverage, true))
        } else {
            Err(OverBudget)
        }
    }

    /// `fill(fillRule)`: the current path in the fill style, with the global
    /// alpha and the composite operation. Does nothing without a subpath of
    /// two points, or under a singular matrix.
    pub fn fill(&mut self, rule: FillRule) {
        if self.has_effects() {
            let extent = self.path.extent();
            self.with_effects(extent, true, &mut |c| c.fill(rule));
            return;
        }
        if self.bitmap.is_none() || self.state.transform.is_singular() {
            return;
        }
        if !self.path.subpaths().iter().any(|s| s.points.len() >= 2) {
            return;
        }
        // A rectangle on whole pixels fills as a rectangle (the fast path of
        // `fillRect`).
        if let Some((lo_x, hi_x, lo_y, hi_y)) = raster::whole_rect(&self.path) {
            if !self.budget.spend_work(3) {
                return;
            }
            let shape = Axis::new(lo_x, hi_x, self.width)
                .zip(Axis::new(lo_y, hi_y, self.height))
                .map_or(Shape::Empty, |(x, y)| Shape::Rect { x, y });
            self.fill_shape(&shape);
            return;
        }
        let Ok((coverage, is_rect)) = self.path_coverage(rule) else {
            return;
        };
        let shape = coverage.map_or(Shape::Empty, |mut coverage| {
            // Measured on the edges of rectangles only; the edges of the
            // general rasterizer are exact (sloped edges match Chromium).
            if is_rect {
                coverage.for_fill();
            }
            Shape::Map(coverage)
        });
        self.fill_shape(&shape);
    }

    /// `clip(fillRule)`: the clipping region becomes its intersection with
    /// the current path (an empty path clips everything). The path stays.
    pub fn clip(&mut self, rule: FillRule) {
        if self.bitmap.is_none() {
            return;
        }
        // A rectangle on whole pixels inside a clip that has no mask is the
        // intersection of two rectangles: no coverage map.
        let old_whole = self.state.clip.as_ref().is_none_or(|c| c.0.is_whole());
        if old_whole && let Some((lo_x, hi_x, lo_y, hi_y)) = raster::whole_rect(&self.path) {
            if !self.budget.spend_work(3) {
                self.state.clip = Some(ClipRef(Rc::new(Clip::empty(&self.budget))));
                return;
            }
            let (ox0, oy0, ox1, oy1) = self.clip_bounds();
            let (width, height) = (f64::from(self.width), f64::from(self.height));
            let edge = |v: f64, limit: f64| v.clamp(0.0, limit) as u32;
            let bounds = (
                edge(lo_x, width).max(ox0),
                edge(lo_y, height).max(oy0),
                edge(hi_x, width).min(ox1),
                edge(hi_y, height).min(oy1),
            );
            self.state.clip = Some(ClipRef(Rc::new(Clip::rect(bounds, &self.budget))));
            return;
        }
        let made = self.path_coverage(rule).ok().and_then(|(coverage, _)| {
            let old = self.state.clip.as_ref().map(|c| &*c.0);
            match coverage {
                Some(shape) => {
                    let clip = Clip::intersect(old, &shape, &self.budget);
                    if clip.is_none() {
                        self.budget
                            .note_skipped("a clip: the memory of the canvases is used up");
                    }
                    clip
                }
                None => Some(Clip::empty(&self.budget)),
            }
        });
        // A clip that could not be made clips everything.
        let clip = made.unwrap_or_else(|| Clip::empty(&self.budget));
        self.state.clip = Some(ClipRef(Rc::new(clip)));
    }

    /// `isPointInPath(x, y, fillRule)`: true if the point (in canvas
    /// coordinates, not changed by the transform) is inside the current path
    /// or on its edge. False for a non-finite number or when the task's work
    /// is used up.
    pub fn is_point_in_path(&self, x: f64, y: f64, rule: FillRule) -> bool {
        if !(x.is_finite() && y.is_finite()) {
            return false;
        }
        let points = u64::try_from(self.path.len()).unwrap_or(u64::MAX);
        // A point takes 2 to 3 ns: one solid pixel.
        if !self.budget.spend_work(points.saturating_add(1)) {
            return false;
        }
        raster::contains(&self.path, (x, y), rule)
    }
}

#[cfg(test)]
mod tests;
