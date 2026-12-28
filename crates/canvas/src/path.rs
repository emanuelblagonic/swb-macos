//! The current path of a 2D context (HTML "path objects",
//! <https://html.spec.whatwg.org/multipage/canvas.html#path-objects>): the
//! subpaths that `moveTo`, `lineTo`, `rect`, `arc`, `ellipse`, `arcTo` and
//! the curve methods build, kept as polylines in device space (the standard:
//! each point is transformed by the matrix of its call).
//!
//! Curves are flattened when they are added, by the textbook bounds of the
//! distance between a curve and its polygon (ADR 0051 section 10; the
//! constants [`TOLERANCE`] and [`MIN_STEPS_PER_QUARTER`] are fitted to the
//! answers of Chromium 148):
//!
//! - An arc of radius `r` (device pixels) and sweep `t` is cut into `n`
//!   equal steps, the smallest `n` for which the sagitta of a step,
//!   `r (1 - cos(t / 2n))`, is at most [`TOLERANCE`], and which is at least
//!   [`MIN_STEPS_PER_QUARTER`] per quarter turn.
//! - A quadratic Bezier curve is cut into `n` equal steps in the parameter,
//!   the smallest `n` for which the distance bound `|p0 - 2 c + p| / (4 n^2)`
//!   (from the second derivative; interpolation error `h^2 / 8 * max|B''|`)
//!   is at most [`TOLERANCE`]. A cubic curve uses `3 M / (4 n^2)`, `M` the
//!   larger of the two second differences of its control points.
//!
//! The polygons are inscribed in the curves (the vertices lie on them).
//! Each subpath also keeps its curves ([`Curve`], [`CurveSpan`]) and the
//! rules by which a stroke cuts them again (ADR 0052 section 2): fills use
//! the polygons only.

#![allow(
    clippy::many_single_char_names,
    reason = "the names of the standard: x, y, r"
)]

use std::f64::consts::{FRAC_PI_2, PI};

use crate::Matrix;
use crate::stroke::MAX_COORDINATE;

/// A point in device space.
pub(crate) type Pt = (f64, f64);

/// The most points that a path holds; further points are dropped (a path of
/// 2 Mi points is 32 MiB, and its edges 96 MiB while it is filled). The
/// curve spans count too ([`SPAN_POINTS`]).
pub(crate) const MAX_POINTS: usize = 1 << 21;

/// The points that one [`CurveSpan`] counts for against [`MAX_POINTS`]: it
/// takes 88 bytes (two `usize` and a [`Curve`] of 72 bytes) and a point
/// takes 16, so it equals ceil(88 / 16) = 6 points (96 bytes). The points
/// and the spans together then take at most `16 * (points + 6 * spans)`
/// <= 16 * `MAX_POINTS` = 32 MiB, where the points alone would allow 2^21
/// one-step curves, 185 MB of spans.
const SPAN_POINTS: usize = 6;

/// The largest distance of a curve from its polygon, in device pixels. The
/// value is the sagitta of a 16-gon at radius 10 (0.19 px), the largest
/// circle that the probe measured, where Chromium's polygon still has 16
/// sides (fitted, ADR 0051 section 10).
const TOLERANCE: f64 = 0.2;

/// The fewest steps of an arc per quarter turn: Chromium's circles of radius
/// 3.5 to 10 are polygons of 16 sides (fitted to the probe answers; the
/// sagitta rule alone gives fewer steps below a radius of 10, more above).
const MIN_STEPS_PER_QUARTER: f64 = 4.0;

/// The most line segments of one Bezier curve or of one arc.
const MAX_CHORDS: usize = 4096;

/// A curve of a subpath in device space, kept next to its polygon so that a
/// stroke can cut it finer (ADR 0052 section 2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Curve {
    /// The image of the arc of the unit circle from the angle `start`
    /// through `sweep` radians under `map` (the arc's center, rotation and
    /// radii, and the transform).
    Arc { map: Matrix, start: f64, sweep: f64 },
    /// A quadratic Bezier curve: start, control point, end.
    Quad(Pt, Pt, Pt),
    /// A cubic Bezier curve: start, two control points, end.
    Cubic(Pt, Pt, Pt, Pt),
}

/// A curve and the points of its polygon in a subpath: `points[first]` is
/// its start, `points[last]` its end, the points between are inner points
/// of the curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CurveSpan {
    pub(crate) first: usize,
    pub(crate) last: usize,
    pub(crate) curve: Curve,
}

/// The radius in device pixels below which the outline of a stroke keeps
/// the path's polygon of an arc (16 sides a circle, ADR 0051 section 10)
/// instead of a finer one. Fitted: Chromium's circles of radius 3.5 to 10
/// are polygons of 16 sides, and the strokes of the probe's circles of
/// radius 8 and 9 fit them better than the finer polygon (`circle_r9_w2`:
/// 33 levels against 59, `sel_rx9_w1.6` 19 against 39; the sum of the keys
/// 19,098 against 19,136 levels; a bound of 11 to 13 is no better).
const SMALL_RADIUS: f64 = 10.0;

/// The largest sagitta of the polygon on which a stroke measures the dashes
/// of an arc ([`Curve::measure_steps`]), in device pixels. Fitted: Chromium
/// measures the dashes of circles of radius 3 and 5 on 8 sides, 8 to 24 on
/// 16, 30 to 100 on 32 and 150 on 64 (`canvas-stroke-geometry.json`
/// `dash-ends-on-circles`: the length per turn is the polygon's); the
/// sagittas allowed lie between 0.48 (32 sides at radius 100) and 0.58 (16
/// sides at radius 30).
const MEASURE_SAGITTA: f64 = 0.5;

/// The largest sagitta of the polygon of an arc in a hairline
/// ([`Curve::hairline_steps`]), in device pixels. Fitted: Chromium's
/// hairline circles of radius 12 and 16 have 16 sides (`circle_r16_w1`: 104
/// levels from the path's 20 sides, 20 from 16), those of radius 20 and 30
/// have 32 (`circle_r20_w1`, `circle_r30_w1`: 1 level), the circles of radius
/// 5 and 6 have 16 (`w*_dd`, `circle_opaque_r6`); the sagittas allowed lie
/// between 0.31 (16 sides at radius 16) and 0.38 (16 sides at radius 20).
const HAIRLINE_SAGITTA: f64 = 0.35;

/// The largest distance bound of the polygon of a Bezier curve in a
/// hairline ([`Curve::hairline_steps`]), in device pixels. Fitted to the
/// game's quadratic curve of width 1 (`quad_game_w1`: 49 levels with the
/// path's polygon, 1 with a power of two of steps at 0.4).
const HAIRLINE_BEZIER: f64 = 0.4;

impl Curve {
    /// The point at the parameter `t` in 0..=1.
    pub(crate) fn at(&self, t: f64) -> Pt {
        match *self {
            Curve::Arc { map, start, sweep } => {
                let (s, c) = (start + sweep * t).sin_cos();
                map.apply(snap_trig(c), snap_trig(s))
            }
            Curve::Quad(p0, c, p) => {
                let u = 1.0 - t;
                (
                    u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p.0,
                    u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p.1,
                )
            }
            Curve::Cubic(p0, c1, c2, p) => {
                let u = 1.0 - t;
                let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                (
                    a * p0.0 + b * c1.0 + c * c2.0 + d * p.0,
                    a * p0.1 + b * c1.1 + c * c2.1 + d * p.1,
                )
            }
        }
    }

    /// The number of equal steps in the parameter of the curve in a stroke's
    /// outline, within `tolerance` device pixels of the curve's offset at
    /// `offset` px: for an arc, the sagitta rule of [`arc_steps_for`] at the
    /// larger semi-axis plus `offset`, without the minimum per quarter turn,
    /// or the path's own steps below a radius of [`SMALL_RADIUS`]; for a
    /// Bezier curve, the distance bound of [`quad_chords`] and
    /// [`cubic_chords`]. At most [`MAX_CHORDS`].
    pub(crate) fn steps(&self, tolerance: f64, offset: f64) -> usize {
        match *self {
            Curve::Arc { map, sweep, .. } => {
                let r = Curve::radius(&map);
                if r < SMALL_RADIUS {
                    return arc_steps_for(r, sweep);
                }
                // An infinite offset counts as the largest one that a
                // stroke draws, so that it gives the most chords as 1e30 does.
                sagitta_steps(r + offset.min(MAX_COORDINATE), sweep, tolerance)
            }
            Curve::Quad(p0, c, p) => {
                let d = (p0.0 - 2.0 * c.0 + p.0).hypot(p0.1 - 2.0 * c.1 + p.1);
                bezier_steps_for(d / 4.0, tolerance)
            }
            Curve::Cubic(p0, c1, c2, p) => {
                let d1 = (p0.0 - 2.0 * c1.0 + c2.0).hypot(p0.1 - 2.0 * c1.1 + c2.1);
                let d2 = (c1.0 - 2.0 * c2.0 + p.0).hypot(c1.1 - 2.0 * c2.1 + p.1);
                bezier_steps_for(0.75 * d1.max(d2), tolerance)
            }
        }
    }

    /// The larger semi-axis of an arc in device pixels.
    fn radius(map: &Matrix) -> f64 {
        (map.a.hypot(map.b)).max(map.c.hypot(map.d))
    }

    /// The number of equal steps of the polygon on which a stroke measures
    /// the dashes of the curve: for an arc, [`turn_steps`] at
    /// [`MEASURE_SAGITTA`]; for a Bezier curve, the steps of the path's
    /// polygon (the dashes on a quadratic curve fit Chromium's best so:
    /// `quad_p33`).
    pub(crate) fn measure_steps(&self) -> usize {
        match *self {
            Curve::Arc { map, sweep, .. } => {
                turn_steps(Curve::radius(&map), sweep, MEASURE_SAGITTA)
            }
            Curve::Quad(p0, c, p) => quad_chords(p0, c, p),
            Curve::Cubic(p0, c1, c2, p) => cubic_chords(p0, c1, c2, p),
        }
    }

    /// The number of equal steps of the polygon of the curve in a hairline:
    /// for an arc, [`turn_steps`] at [`HAIRLINE_SAGITTA`]; for a Bezier curve,
    /// the power of two of steps at or above the steps of the distance bound
    /// [`HAIRLINE_BEZIER`].
    pub(crate) fn hairline_steps(&self) -> usize {
        match *self {
            Curve::Arc { map, sweep, .. } => {
                turn_steps(Curve::radius(&map), sweep, HAIRLINE_SAGITTA)
            }
            Curve::Quad(..) | Curve::Cubic(..) => self
                .steps(HAIRLINE_BEZIER, 0.0)
                .next_power_of_two()
                .min(MAX_CHORDS),
        }
    }
}

/// The steps of an arc of radius `r` (device pixels) through `sweep`
/// radians on a polygon of 8 times a power of two of sides per whole turn,
/// the fewest whose sagitta is at most `sagitta`, in proportion to the
/// sweep (at least 1, at most [`MAX_CHORDS`]).
fn turn_steps(r: f64, sweep: f64, sagitta: f64) -> usize {
    let mut turn = 8.0;
    while turn < MAX_CHORDS as f64 && r * (1.0 - (PI / turn).cos()) > sagitta {
        turn *= 2.0;
    }
    let steps = turn * sweep.abs() / (2.0 * PI);
    (steps - 1e-9).ceil().clamp(1.0, MAX_CHORDS as f64) as usize
}

/// The steps of an arc of radius `r` through `sweep` radians whose sagitta
/// is at most `tolerance` (no minimum per quarter turn).
fn sagitta_steps(r: f64, sweep: f64, tolerance: f64) -> usize {
    let theta = sweep.abs();
    if !(r.is_finite() && theta.is_finite() && tolerance > 0.0) {
        return 1;
    }
    let n = if r <= tolerance / 2.0 {
        1.0
    } else {
        theta / (2.0 * (1.0 - tolerance / r).acos())
    };
    (n - 1e-9).ceil().clamp(1.0, MAX_CHORDS as f64) as usize
}

/// The steps of a Bezier curve whose distance bound is `c / n^2`: the
/// smallest `n` with `c / n^2 <= tolerance`.
fn bezier_steps_for(c: f64, tolerance: f64) -> usize {
    if !(c.is_finite() && tolerance > 0.0) {
        return MAX_CHORDS;
    }
    (c / tolerance).sqrt().ceil().clamp(1.0, MAX_CHORDS as f64) as usize
}

/// A subpath: its points and whether `closePath` closed it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Subpath {
    pub(crate) points: Vec<Pt>,
    pub(crate) closed: bool,
    /// For each point, true if it is an inner point of a curve: a stroke
    /// offsets it along the curve's normal instead of joining two segments
    /// there. Empty if no point is.
    pub(crate) smooth: Vec<bool>,
    /// The subpath is one arc of a whole turn that ends at its start: a
    /// stroke joins the end to the start as if it were closed (measured: a
    /// stroked circle has no cap or notch at angle 0; fills close every
    /// subpath anyway).
    pub(crate) whole_turn: bool,
    /// The subpath was started by `closePath` or `rect()` at the start of
    /// the one before (HTML: they "create a new subpath"), not by `moveTo`.
    implicit: bool,
    /// The curves of the subpath, in the order of their points.
    pub(crate) curves: Vec<CurveSpan>,
}

impl Subpath {
    /// A subpath of one point.
    fn at(p: Pt) -> Subpath {
        Subpath {
            points: vec![p],
            ..Subpath::default()
        }
    }

    /// The subpath of one point that `closePath` or `rect()` starts.
    fn implicit_at(p: Pt) -> Subpath {
        Subpath {
            implicit: true,
            ..Subpath::at(p)
        }
    }

    /// Adds a point that is not smooth.
    fn push(&mut self, p: Pt) {
        self.points.push(p);
        if !self.smooth.is_empty() {
            self.smooth.push(false);
        }
        self.whole_turn = false;
    }

    /// Marks the points from `first` to the one before the last smooth.
    fn mark_smooth(&mut self, first: usize) {
        let n = self.points.len();
        self.smooth.resize(n, false);
        for s in self.smooth.iter_mut().take(n.saturating_sub(1)).skip(first) {
            *s = true;
        }
    }
}

/// The current path.
#[derive(Clone, Debug, Default)]
pub(crate) struct Path {
    subpaths: Vec<Subpath>,
    count: usize,
    /// The points that the curve spans count for ([`SPAN_POINTS`] each);
    /// [`Path::len`] does not include them.
    span_cost: usize,
    /// True once a point was dropped at [`MAX_POINTS`] (logged once).
    overflowed: bool,
}

impl Path {
    /// `beginPath()`.
    pub(crate) fn clear(&mut self) {
        self.subpaths.clear();
        self.count = 0;
        self.span_cost = 0;
        self.overflowed = false;
    }

    /// The path moved by `(dx, dy)` device pixels.
    pub(crate) fn translated(&self, dx: f64, dy: f64) -> Path {
        let mut moved = self.clone();
        let shift = |p: &mut Pt| {
            p.0 += dx;
            p.1 += dy;
        };
        for sub in &mut moved.subpaths {
            sub.points.iter_mut().for_each(shift);
            for span in &mut sub.curves {
                match &mut span.curve {
                    Curve::Arc { map, .. } => {
                        map.e += dx;
                        map.f += dy;
                    }
                    Curve::Quad(a, b, c) => [a, b, c].into_iter().for_each(shift),
                    Curve::Cubic(a, b, c, d) => [a, b, c, d].into_iter().for_each(shift),
                }
            }
        }
        moved
    }

    /// The bounds of the points, `None` without a point.
    pub(crate) fn extent(&self) -> Option<[f64; 4]> {
        crate::layer::extent_of(self.subpaths.iter().flat_map(|s| s.points.iter().copied()))
    }

    /// Adds the subpaths of `other` (a path that `addPath` adds) after its
    /// own; the points past the limit are dropped. The subpaths move, so
    /// that no point is copied, and an empty path takes all of `other` at
    /// once. Returns the number of subpaths moved one by one.
    pub(crate) fn append(&mut self, other: Path) -> usize {
        if self.subpaths.is_empty() {
            let overflowed = self.overflowed || other.overflowed;
            *self = other;
            self.overflowed = overflowed;
            return 0;
        }
        let mut moved = 0;
        for sub in other.subpaths {
            let spans = sub.curves.len().saturating_mul(SPAN_POINTS);
            if !self.room(sub.points.len().saturating_add(spans)) {
                break;
            }
            self.count += sub.points.len();
            self.span_cost += spans;
            self.subpaths.push(sub);
            moved += 1;
        }
        moved
    }

    /// The subpaths.
    pub(crate) fn subpaths(&self) -> &[Subpath] {
        &self.subpaths
    }

    /// The number of points.
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    /// The last point of the last subpath.
    pub(crate) fn current(&self) -> Option<Pt> {
        self.subpaths.last().and_then(|s| s.points.last()).copied()
    }

    /// True if `n` more points fit (with the curve spans, [`SPAN_POINTS`]
    /// each); logs the first time that they do not.
    fn room(&mut self, n: usize) -> bool {
        if self.count.saturating_add(self.span_cost).saturating_add(n) <= MAX_POINTS {
            return true;
        }
        if !self.overflowed {
            self.overflowed = true;
            log::warn!("a canvas path has more than {MAX_POINTS} points: the rest is dropped");
        }
        false
    }

    /// `moveTo`: a new subpath with the point. A subpath that holds only
    /// its start point is replaced (the same shape, less memory).
    pub(crate) fn move_to(&mut self, p: Pt) {
        if let Some(last) = self.subpaths.last_mut()
            && last.points.len() == 1
            && !last.closed
        {
            last.points[0] = p;
            last.implicit = false;
            return;
        }
        if !self.room(1) {
            return;
        }
        self.subpaths.push(Subpath::at(p));
        self.count += 1;
    }

    /// "Ensure there is a subpath for the point".
    pub(crate) fn ensure(&mut self, p: Pt) {
        if self.subpaths.is_empty() {
            self.move_to(p);
        }
    }

    /// `lineTo`: a straight line from the current point. Without a subpath
    /// the point starts one and is added again: a line of no length, as in
    /// Chromium (measured: a lone `lineTo` strokes as a dot with round and
    /// square caps, a lone `moveTo` draws nothing). After a `closePath` of a
    /// one-point subpath, a new subpath starts at that point.
    pub(crate) fn line_to(&mut self, p: Pt) {
        if self.subpaths.is_empty() {
            self.move_to(p);
        }
        if let Some(last) = self.subpaths.last()
            && last.closed
            && let Some(&start) = last.points.first()
        {
            if !self.room(1) {
                return;
            }
            self.subpaths.push(Subpath::at(start));
            self.count += 1;
        }
        if !self.room(1) {
            return;
        }
        if let Some(last) = self.subpaths.last_mut() {
            last.push(p);
            self.count += 1;
        }
    }

    /// A closed polygon of `points` (the outline of a stroke); false if the
    /// path has no room for it.
    pub(crate) fn polygon(&mut self, points: &[Pt]) -> bool {
        if !self.room(points.len()) {
            return false;
        }
        self.subpaths.push(Subpath {
            points: points.to_vec(),
            closed: true,
            ..Subpath::default()
        });
        self.count += points.len();
        true
    }

    /// `closePath`: marks the last subpath closed and starts a new one at
    /// its first point. A subpath of one point that `moveTo` started is
    /// marked closed and stays the last (it strokes as a dot with round or
    /// square caps; fills ignore it); the next `lineTo` starts the new
    /// subpath at its point. On the one-point subpath that a `closePath` or
    /// `rect()` started, `closePath` does nothing (measured: `rect();
    /// closePath()` and a second `closePath()` after a polygon draw no dot,
    /// `stroke-close-degenerate`).
    pub(crate) fn close(&mut self) {
        let Some(last) = self.subpaths.last_mut() else {
            return;
        };
        if last.points.len() < 2 {
            last.closed |= !last.implicit;
            return;
        }
        let start = last.points[0];
        last.closed = true;
        if self.room(1) {
            self.subpaths.push(Subpath::implicit_at(start));
            self.count += 1;
        }
    }

    /// `rect`: a closed subpath of the four corners, then a new subpath at
    /// the first.
    pub(crate) fn rect(&mut self, corners: [Pt; 4]) {
        if !self.room(5) {
            return;
        }
        self.subpaths.push(Subpath {
            points: corners.to_vec(),
            closed: true,
            ..Subpath::default()
        });
        self.subpaths.push(Subpath::implicit_at(corners[0]));
        self.count += 5;
    }

    /// A quadratic Bezier curve from the current point.
    pub(crate) fn quad_to(&mut self, c: Pt, p: Pt) {
        let Some(p0) = self.current() else {
            return;
        };
        self.bezier(Curve::Quad(p0, c, p), quad_chords(p0, c, p), p);
    }

    /// A cubic Bezier curve from the current point.
    pub(crate) fn cubic_to(&mut self, c1: Pt, c2: Pt, p: Pt) {
        let Some(p0) = self.current() else {
            return;
        };
        self.bezier(Curve::Cubic(p0, c1, c2, p), cubic_chords(p0, c1, c2, p), p);
    }

    /// The polygon of `n` equal steps of a Bezier curve that ends at `p`,
    /// from the current point.
    fn bezier(&mut self, curve: Curve, n: usize, p: Pt) {
        if !self.room(n + SPAN_POINTS) {
            return;
        }
        let first = self.next_index();
        for i in 1..=n {
            let point = curve.at(i as f64 / n as f64);
            self.line_to(if i == n { p } else { point });
        }
        self.mark_smooth(first);
        self.add_curve(first.saturating_sub(1), n, curve);
    }

    /// The index that the next point of the last subpath gets.
    fn next_index(&self) -> usize {
        self.subpaths.last().map_or(0, |s| s.points.len())
    }

    /// Marks the points of the last subpath from `first` to the one before
    /// the last as inner points of a curve.
    fn mark_smooth(&mut self, first: usize) {
        if let Some(last) = self.subpaths.last_mut() {
            last.mark_smooth(first);
        }
    }

    /// Records `curve` as the points from `first` to `first + steps` of the
    /// last subpath, if they are all there (a full path or a point that was
    /// not finite leaves the polygon alone).
    fn add_curve(&mut self, first: usize, steps: usize, curve: Curve) {
        let Some(sub) = self.subpaths.last_mut() else {
            return;
        };
        let last = first + steps;
        if steps > 0 && last + 1 == sub.points.len() {
            sub.curves.push(CurveSpan { first, last, curve });
            self.span_cost += SPAN_POINTS;
        }
    }

    /// The arc of the ellipse with center `(cx, cy)`, radii `rx` and `ry`,
    /// rotated by `rotation`, from the parametric angle `start` through
    /// `sweep` radians (|sweep| at most 2 pi), under `m`. A line joins the
    /// current point to the arc's start (a subpath starts there if there is
    /// none). Nothing changes if a device point is not finite.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn arc(
        &mut self,
        m: &Matrix,
        (cx, cy): Pt,
        (rx, ry): Pt,
        rotation: f64,
        start: f64,
        sweep: f64,
    ) {
        // A full path takes no more points: skip the work of cutting the arc.
        if !self.room(1) {
            return;
        }
        let map = m
            .then_before(&Matrix::new(1.0, 0.0, 0.0, 1.0, cx, cy))
            .then_before(&Matrix::rotation(rotation))
            .then_before(&Matrix::new(rx, 0.0, 0.0, ry, 0.0, 0.0));
        if !(start.is_finite() && sweep.is_finite() && map.is_finite()) {
            return;
        }
        let steps = arc_steps(&map, sweep);
        let point = |i: usize| {
            // `max(1)`: a guard against a division by zero; `arc_steps`
            // gives at least one step for any sweep that reaches this point.
            let angle = start + sweep * (i as f64 / steps.max(1) as f64);
            let (s, c) = angle.sin_cos();
            map.apply(snap_trig(c), snap_trig(s))
        };
        let begin = point(0);
        let end = point(steps);
        if !(begin.0.is_finite() && begin.1.is_finite() && end.0.is_finite() && end.1.is_finite()) {
            return;
        }
        if self.subpaths.is_empty() {
            self.move_to(begin);
        } else {
            self.line_to(begin);
        }
        if !self.room(steps + SPAN_POINTS) {
            return;
        }
        let at_begin = self.next_index().saturating_sub(1);
        for i in 1..=steps {
            let p = point(i);
            if p.0.is_finite() && p.1.is_finite() {
                self.line_to(p);
            }
        }
        if steps == 0 {
            // An arc of no sweep is a line of no length (measured: it
            // strokes as a dot with round and square caps).
            self.line_to(begin);
        }
        // An arc with a radius of 0 is a line back and forth, not a curve
        // (measured: `ellipse_zero_rx` has flat ends where a curve's cusp
        // is round).
        if !map.is_singular() {
            self.mark_smooth(at_begin + 1);
            self.add_curve(at_begin, steps, Curve::Arc { map, start, sweep });
        }
        // A whole turn that is all of its subpath ends where it starts: a
        // stroke joins it there.
        if sweep.abs() >= 2.0 * PI
            && !map.is_singular()
            && let Some(last) = self.subpaths.last_mut()
            && last
                .points
                .get(..=at_begin)
                .is_some_and(|s| s.iter().all(|p| *p == begin))
            && last.points.len() > at_begin + 2
        {
            last.whole_turn = true;
            if let Some(s) = last.smooth.get_mut(at_begin) {
                *s = true;
            }
        }
    }
}

/// The number of steps of an arc of the unit circle through `sweep` radians
/// under `map` (which includes the radii): the smallest `n` for which the
/// sagitta `r (1 - cos(sweep / 2n))` of a step is at most [`TOLERANCE`], `r`
/// the larger semi-axis in device pixels (the sagitta of the polygon of an
/// ellipse is at most that of its widest circle), and at least
/// [`MIN_STEPS_PER_QUARTER`] per quarter turn. No sweep, no step.
fn arc_steps(map: &Matrix, sweep: f64) -> usize {
    let theta = sweep.abs();
    if theta == 0.0 {
        return 0;
    }
    arc_steps_for(Curve::radius(map), theta)
}

/// The steps of an arc of radius `r` (device pixels) through `sweep`
/// radians: the rule of [`arc_steps`].
pub(crate) fn arc_steps_for(r: f64, sweep: f64) -> usize {
    let theta = sweep.abs();
    if theta == 0.0 {
        return 0;
    }
    if !r.is_finite() || !theta.is_finite() {
        return 1;
    }
    // r (1 - cos(x)) <= tol  <=>  x <= acos(1 - tol / r); a step spans 2x.
    // A radius of at most tol / 2 needs no more than the minimum below.
    let by_sagitta = if r <= TOLERANCE / 2.0 {
        0.0
    } else {
        theta / (2.0 * (1.0 - TOLERANCE / r).acos())
    };
    let by_minimum = theta / FRAC_PI_2 * MIN_STEPS_PER_QUARTER;
    (by_sagitta.max(by_minimum) - 1e-9)
        .ceil()
        .clamp(1.0, MAX_CHORDS as f64) as usize
}

/// The steps of a Bezier curve for the bound `error_bound(n) = c / n^2`:
/// the smallest `n` with `c / n^2 <= TOLERANCE`.
fn bezier_steps(c: f64) -> usize {
    if !c.is_finite() {
        return MAX_CHORDS;
    }
    (c / TOLERANCE).sqrt().ceil().clamp(1.0, MAX_CHORDS as f64) as usize
}

/// The line segments of a quadratic Bezier curve: the distance bound of
/// `n` equal steps is `|p0 - 2 c + p| / (4 n^2)`.
fn quad_chords(p0: Pt, c: Pt, p: Pt) -> usize {
    let d = (p0.0 - 2.0 * c.0 + p.0).hypot(p0.1 - 2.0 * c.1 + p.1);
    bezier_steps(d / 4.0)
}

/// The line segments of a cubic Bezier curve: the distance bound of `n`
/// equal steps is `3 M / (4 n^2)`, `M` the larger second difference of the
/// control points.
fn cubic_chords(p0: Pt, c1: Pt, c2: Pt, p: Pt) -> usize {
    let d1 = (p0.0 - 2.0 * c1.0 + c2.0).hypot(p0.1 - 2.0 * c1.1 + c2.1);
    let d2 = (c1.0 - 2.0 * c2.0 + p.0).hypot(c1.1 - 2.0 * c2.1 + p.1);
    bezier_steps(0.75 * d1.max(d2))
}

/// `v`, or 0 if it is within rounding of 0 (the sine of pi is 1.2e-16).
fn snap_trig(v: f64) -> f64 {
    if v.abs() < 1e-15 { 0.0 } else { v }
}

/// The sweep of an arc from `start` to `end` (HTML "ellipse()": a sweep of
/// 2 pi or more is the whole circle, otherwise the angle is taken modulo
/// 2 pi in the direction of the arc). An end that is a whole number of turns
/// away from a different start is the whole circle too (measured: a
/// counter-clockwise `arc(x, y, r, 0, 2 * Math.PI, true)` and a clockwise
/// `arc(x, y, r, 2 * Math.PI, 0)` draw a circle in Chromium); the same angle
/// twice is no sweep.
pub(crate) fn sweep(start: f64, end: f64, ccw: bool) -> f64 {
    let tau = 2.0 * PI;
    let d = end - start;
    if !ccw {
        if d >= tau {
            tau
        } else if d >= 0.0 {
            d
        } else {
            tau - (-d) % tau
        }
    } else if -d >= tau {
        -tau
    } else if d <= 0.0 {
        d
    } else {
        -(tau - d % tau)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_path_starts_a_new_subpath_at_its_start() {
        let mut path = Path::default();
        path.move_to((1.0, 1.0));
        path.line_to((5.0, 1.0));
        path.line_to((5.0, 5.0));
        path.close();
        path.line_to((9.0, 9.0));
        assert_eq!(path.subpaths().len(), 2);
        assert!(path.subpaths()[0].closed);
        assert_eq!(path.subpaths()[1].points, [(1.0, 1.0), (9.0, 9.0)]);
    }

    #[test]
    fn move_to_replaces_a_lone_point() {
        let mut path = Path::default();
        for i in 0..1000 {
            path.move_to((f64::from(i), 0.0));
        }
        assert_eq!(path.subpaths().len(), 1);
        assert_eq!(path.len(), 1);
        path.close();
        path.close();
        assert_eq!(path.subpaths().len(), 1);
    }

    #[test]
    fn close_path_closes_a_lone_move_to_but_not_the_subpath_that_close_started() {
        let mut path = Path::default();
        path.move_to((1.0, 1.0));
        path.close();
        assert!(path.subpaths()[0].closed);
        let mut path = Path::default();
        path.rect([(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 4.0)]);
        path.close();
        path.close();
        assert_eq!(path.subpaths().len(), 2);
        assert!(!path.subpaths()[1].closed);
        let mut path = Path::default();
        path.move_to((0.0, 0.0));
        path.line_to((4.0, 0.0));
        path.close();
        path.close();
        assert!(!path.subpaths()[1].closed);
        // A moveTo replaces the point: then it is the moveTo's subpath.
        path.move_to((2.0, 2.0));
        path.close();
        assert!(path.subpaths()[1].closed);
    }

    #[test]
    fn the_sweep_follows_the_standard() {
        let tau = 2.0 * PI;
        assert!((sweep(0.0, 5.0 * PI, false) - tau).abs() < 1e-12);
        assert!((sweep(0.0, -5.0 * PI, true) + tau).abs() < 1e-12);
        assert!((sweep(PI, 0.0, false) - PI).abs() < 1e-12);
        assert!((sweep(0.0, PI, true) + PI).abs() < 1e-12);
        assert_eq!(sweep(1.0, 1.0, false), 0.0);
        assert_eq!(sweep(1.0, 1.0, true), 0.0);
        // A whole number of turns between different angles: the circle.
        assert!((sweep(0.0, tau, true) + tau).abs() < 1e-12);
        assert!((sweep(tau, 0.0, false) - tau).abs() < 1e-12);
    }

    #[test]
    fn circles_have_at_least_sixteen_sides_and_the_sagitta_bound() {
        // Radius 0.5 to 10: 16 sides (4 per quarter turn).
        for r in [0.5, 1.0, 3.5, 4.0, 5.0, 10.0] {
            let mut path = Path::default();
            path.arc(&Matrix::IDENTITY, (7.0, 7.0), (r, r), 0.0, 0.0, 2.0 * PI);
            // The start point and the steps.
            assert_eq!(path.len(), 1 + 16, "radius {r}");
        }
        // Larger circles: the sagitta of a side is at most the tolerance.
        for r in [30.0, 100.0, 1000.0] {
            let mut path = Path::default();
            path.arc(&Matrix::IDENTITY, (0.0, 0.0), (r, r), 0.0, 0.0, 2.0 * PI);
            let steps = path.len() - 1;
            assert!(steps > 16, "radius {r}");
            let sagitta = r * (1.0 - (PI / steps as f64).cos());
            assert!(sagitta <= TOLERANCE + 1e-9, "radius {r}: {sagitta}");
            // One side fewer would break the bound.
            let fewer = r * (1.0 - (PI / (steps - 1) as f64).cos());
            assert!(fewer > TOLERANCE, "radius {r}: {fewer}");
        }
    }

    #[test]
    fn a_zero_sweep_adds_a_line_of_no_length() {
        let mut path = Path::default();
        path.arc(&Matrix::IDENTITY, (7.0, 7.0), (5.0, 5.0), 0.0, 1.0, 0.0);
        assert_eq!(path.len(), 2);
        assert_eq!(path.subpaths()[0].points[0], path.subpaths()[0].points[1]);
    }

    #[test]
    fn curves_mark_their_inner_points_and_a_whole_turn_joins() {
        let mut path = Path::default();
        path.move_to((0.0, 0.0));
        path.line_to((10.0, 0.0));
        path.quad_to((20.0, 0.0), (20.0, 10.0));
        let sub = &path.subpaths()[0];
        let n = sub.points.len();
        assert!(n > 3);
        assert!(!sub.smooth[0] && !sub.smooth[1] && !sub.smooth[n - 1]);
        assert!(sub.smooth[2..n - 1].iter().all(|s| *s));
        assert!(!sub.whole_turn);
        let mut circle = Path::default();
        circle.arc(
            &Matrix::IDENTITY,
            (7.0, 7.0),
            (5.0, 5.0),
            0.0,
            0.0,
            2.0 * PI,
        );
        assert!(circle.subpaths()[0].whole_turn);
        circle.line_to((0.0, 0.0));
        assert!(!circle.subpaths()[0].whole_turn);
    }

    #[test]
    fn the_path_keeps_its_curves_next_to_their_polygons() {
        let mut path = Path::default();
        path.move_to((0.0, 0.0));
        path.line_to((10.0, 0.0));
        path.quad_to((20.0, 0.0), (20.0, 10.0));
        path.arc(&Matrix::IDENTITY, (30.0, 10.0), (10.0, 10.0), 0.0, PI, -PI);
        let sub = &path.subpaths()[0];
        assert_eq!(sub.curves.len(), 2);
        for span in &sub.curves {
            // The ends of each curve are points of its polygon.
            let at = |t: f64| span.curve.at(t);
            let close = |a: Pt, b: Pt| (a.0 - b.0).hypot(a.1 - b.1) < 1e-9;
            assert!(close(at(0.0), sub.points[span.first]));
            assert!(close(at(1.0), sub.points[span.last]));
        }
        assert_eq!(sub.curves[0].first, 1);
        assert_eq!(sub.curves[1].first, sub.curves[0].last + 1);
        assert_eq!(sub.curves[1].last + 1, sub.points.len());
        // A curve that does not fit in the path is not kept.
        let mut full = Path::default();
        full.move_to((0.0, 0.0));
        full.count = MAX_POINTS;
        full.quad_to((5.0, 5.0), (10.0, 0.0));
        assert_eq!(full.subpaths()[0].curves.len(), 0);
    }

    #[test]
    fn dashes_and_hairlines_cut_arcs_into_powers_of_two_per_turn() {
        let circle = |r: f64| Curve::Arc {
            map: Matrix::new(r, 0.0, 0.0, r, 0.0, 0.0),
            start: 0.0,
            sweep: 2.0 * PI,
        };
        // The dashes: 8 sides up to radius 5, 16 up to 24, 32 up to 100.
        for (r, sides) in [
            (3.0, 8),
            (5.0, 8),
            (8.0, 16),
            (24.0, 16),
            (30.0, 32),
            (100.0, 32),
        ] {
            assert_eq!(circle(r).measure_steps(), sides, "radius {r}");
        }
        assert_eq!(circle(150.0).measure_steps(), 64);
        // Hairlines: 16 sides at radius 5 to 16, 32 at 20 and 30.
        for (r, sides) in [(5.0, 16), (16.0, 16), (20.0, 32), (30.0, 32)] {
            assert_eq!(circle(r).hairline_steps(), sides, "radius {r}");
        }
        // A half turn has half the sides.
        let half = Curve::Arc {
            map: Matrix::new(20.0, 0.0, 0.0, 20.0, 0.0, 0.0),
            start: 0.0,
            sweep: PI,
        };
        assert_eq!(half.measure_steps(), 8);
        // A huge or non-finite radius stops at the most chords.
        assert_eq!(circle(1e300).measure_steps(), MAX_CHORDS);
        assert_eq!(circle(f64::NAN).measure_steps(), 8);
        // The outline: the offset circle within the tolerance.
        let steps = circle(20.0).steps(0.05, 1.5);
        let sagitta = 21.5 * (1.0 - (PI / steps as f64).cos());
        assert!(sagitta <= 0.05 && steps > 16, "{steps}");
        // Bezier curves in a hairline: a power of two.
        let quad = Curve::Quad((11.0, 20.0), (15.0, 20.0), (11.0, 31.5));
        assert_eq!(quad.hairline_steps(), 4);
    }

    #[test]
    fn bezier_curves_meet_the_distance_bound() {
        // A quadratic curve of second difference 8 px: n = ceil(sqrt(2 / 0.2)) = 4.
        assert_eq!(quad_chords((0.0, 0.0), (0.0, 4.0), (0.0, 0.0)), 4);
        // A straight curve needs one segment.
        assert_eq!(quad_chords((0.0, 0.0), (1.0, 1.0), (2.0, 2.0)), 1);
        // Cubic: M = 8, bound 6 / n^2 <= 0.2 gives n = 6.
        assert_eq!(
            cubic_chords((0.0, 0.0), (0.0, 4.0), (0.0, 0.0), (0.0, 0.0)),
            6
        );
        // Huge or non-finite curves are capped.
        assert_eq!(
            quad_chords((0.0, 0.0), (1e300, 0.0), (0.0, 0.0)),
            MAX_CHORDS
        );
        assert_eq!(
            quad_chords((0.0, 0.0), (f64::NAN, 0.0), (0.0, 0.0)),
            MAX_CHORDS
        );
    }

    #[test]
    fn the_curve_spans_count_against_the_point_limit() {
        // 2^21 one-step curves: the spans stop the path at about a seventh.
        let mut path = Path::default();
        path.move_to((0.0, 0.0));
        for i in 0..MAX_POINTS {
            // The control point in the middle: a straight curve of 1 step.
            let x = 2.0 * i as f64;
            path.quad_to((x + 1.0, 0.0), (x + 2.0, 0.0));
        }
        let spans: usize = path.subpaths().iter().map(|s| s.curves.len()).sum();
        assert!(
            spans > 0 && path.len() == 1 + spans,
            "{} {spans}",
            path.len()
        );
        assert!(path.len() + SPAN_POINTS * spans <= MAX_POINTS);
        assert!(path.len() + SPAN_POINTS * spans + 1 + SPAN_POINTS > MAX_POINTS);
        // The bytes: points and spans together stay within the limit.
        let bytes = path.len() * size_of::<Pt>() + spans * size_of::<CurveSpan>();
        assert!(bytes <= MAX_POINTS * size_of::<Pt>());
        // The same for arcs.
        let mut arcs = Path::default();
        for _ in 0..MAX_POINTS {
            arcs.arc(&Matrix::IDENTITY, (0.0, 0.0), (1.0, 1.0), 0.0, 0.0, 0.1);
        }
        let spans: usize = arcs.subpaths().iter().map(|s| s.curves.len()).sum();
        assert!(arcs.len() + SPAN_POINTS * spans <= MAX_POINTS);
        // beginPath gives the room back.
        path.clear();
        path.move_to((0.0, 0.0));
        path.quad_to((1.0, 0.0), (2.0, 0.0));
        assert_eq!(path.subpaths()[0].curves.len(), 1);
    }

    #[test]
    fn an_infinite_offset_cuts_a_stroke_like_a_huge_one() {
        let circle = Curve::Arc {
            map: Matrix::new(20.0, 0.0, 0.0, 20.0, 0.0, 0.0),
            start: 0.0,
            sweep: 2.0 * PI,
        };
        assert_eq!(circle.steps(0.05, f64::INFINITY), circle.steps(0.05, 1e30));
        assert_eq!(circle.steps(0.05, f64::INFINITY), MAX_CHORDS);
    }

    #[test]
    fn an_arc_with_a_non_finite_point_adds_nothing() {
        let mut path = Path::default();
        path.arc(
            &Matrix::IDENTITY,
            (1e308, 1e308),
            (1e308, 1e308),
            0.0,
            0.0,
            PI,
        );
        assert_eq!(path.len(), 0);
    }
}
