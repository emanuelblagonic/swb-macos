//! Paths that reach far beyond their target.
//!
//! tiny-skia calculates the edges of a path in 32-bit fixed-point numbers. With
//! points more than about 5e8 px away they overflow, and it panics or draws a wrong
//! area (measured with random paths: none fails up to 1e8 px). A path with a point
//! more than [`FAR`] px away is drawn in another way: its curves are cut into lines,
//! finely only where they are near the target, and the result is clipped to the
//! target. That does not change the pixels of a filled path on the target; a stroke
//! loses its dashes, and one that is wider than [`FAR`] is not drawn.

use tiny_skia::{
    FillRule, Mask, Paint, Path, PathBuilder, PathSegment, PixmapMut, Point, Stroke, Transform,
};

/// The largest distance of a point from the origin of the target, in px, that
/// tiny-skia gets.
const FAR: f32 = 1.0e7;

/// How far beyond the target the clipped path goes, in px.
const MARGIN: f64 = 16.0;

/// The most times that a curve is halved: 1e30 px become less than a pixel in 100
/// steps; a curve that is still not flat then is a line.
const MAX_HALVINGS: u32 = 100;

/// The largest distance of a curve from the line that replaces it, in px.
const FLATNESS: f64 = 0.05;

type Xy = (f64, f64);

/// The target with [`MARGIN`]: left, top, right, bottom.
#[derive(Clone, Copy)]
struct Window([f64; 4]);

/// Like [`PixmapMut::fill_path`], for a path at any distance.
pub(super) fn fill_path(
    target: &mut PixmapMut<'_>,
    path: &Path,
    paint: &Paint<'_>,
    rule: FillRule,
    transform: Transform,
    mask: Option<&Mask>,
) {
    if is_near(path, transform) {
        target.fill_path(path, paint, rule, transform, mask);
        return;
    }
    let window = Window::of(target, 0.0);
    let mut clipped = PathBuilder::new();
    for (points, _) in subpaths(path, transform, &window) {
        push(&mut clipped, &window.clip_polygon(points), true);
    }
    if let Some(clipped) = clipped.finish() {
        let identity = Transform::identity();
        target.fill_path(&clipped, &in_target(paint, transform), rule, identity, mask);
    }
}

/// Like [`PixmapMut::stroke_path`], for a path at any distance. A path with far
/// points has no dashes, and a stroke that is wider than [`FAR`] is not drawn.
pub(super) fn stroke_path(
    target: &mut PixmapMut<'_>,
    path: &Path,
    paint: &Paint<'_>,
    stroke: &Stroke,
    transform: Transform,
    mask: Option<&Mask>,
) {
    let (sx, sy) = transform.get_scale();
    let width = stroke.width * sx.max(sy);
    if !(width.is_finite() && width <= FAR) {
        return;
    }
    // The tip of a miter is at most the limit times half the width away.
    let mut stroke = stroke.clone();
    stroke.miter_limit = stroke.miter_limit.min(FAR / width.max(1.0));
    if is_near(path, transform) {
        target.stroke_path(path, paint, &stroke, transform, mask);
        return;
    }
    let window = Window::of(target, f64::from(width * stroke.miter_limit.max(1.0)));
    let mut clipped = PathBuilder::new();
    for (mut points, closed) in subpaths(path, transform, &window) {
        if closed && let Some(&first) = points.first() {
            points.push(first);
        }
        for piece in window.clip_lines(&points) {
            push(&mut clipped, &piece, false);
        }
    }
    if let Some(clipped) = clipped.finish() {
        stroke.width = width;
        stroke.dash = None;
        let identity = Transform::identity();
        target.stroke_path(
            &clipped,
            &in_target(paint, transform),
            &stroke,
            identity,
            mask,
        );
    }
}

/// True if tiny-skia can draw `path` with `transform`.
fn is_near(path: &Path, transform: Transform) -> bool {
    let near = |v: f32| v.abs() <= FAR;
    path.bounds()
        .transform(transform)
        .is_some_and(|b| near(b.left()) && near(b.top()) && near(b.right()) && near(b.bottom()))
}

/// `paint` for a path that `transform` has been applied to.
fn in_target<'a>(paint: &Paint<'a>, transform: Transform) -> Paint<'a> {
    let mut paint = paint.clone();
    paint.shader.transform(transform);
    paint
}

/// Adds the points as a subpath.
fn push(path: &mut PathBuilder, points: &[Xy], close: bool) {
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            path.move_to(x as f32, y as f32);
        } else {
            path.line_to(x as f32, y as f32);
        }
    }
    if close && !points.is_empty() {
        path.close();
    }
}

/// The subpaths of `path` in the pixels of the target, as lines, and whether each is
/// closed. A curve that does not come near the window is one line.
fn subpaths(path: &Path, ts: Transform, window: &Window) -> Vec<(Vec<Xy>, bool)> {
    let map = |p: Point| {
        let (x, y) = (f64::from(p.x), f64::from(p.y));
        let row = |[across, down, start]: [f32; 3]| {
            f64::from(across) * x + f64::from(down) * y + f64::from(start)
        };
        (row([ts.sx, ts.kx, ts.tx]), row([ts.ky, ts.sy, ts.ty]))
    };
    let mut all: Vec<(Vec<Xy>, bool)> = Vec::new();
    for segment in path.segments() {
        let points: &[Point] = match &segment {
            PathSegment::MoveTo(p) => {
                all.push((vec![map(*p)], false));
                continue;
            }
            PathSegment::Close => {
                if let Some((_, closed)) = all.last_mut() {
                    *closed = true;
                }
                continue;
            }
            PathSegment::LineTo(p) => &[*p],
            PathSegment::QuadTo(c, p) => &[*c, *p],
            PathSegment::CubicTo(c1, c2, p) => &[*c1, *c2, *p],
        };
        // (tiny-skia starts a subpath after a close with a move.)
        let Some((lines, _)) = all.last_mut() else {
            continue;
        };
        let Some(&start) = lines.last() else {
            continue;
        };
        match *points {
            [c, p] => {
                // The same curve as a cubic one.
                let (c, p) = (map(c), map(p));
                let toward = |q: Xy| (q.0 + (c.0 - q.0) * 2.0 / 3.0, q.1 + (c.1 - q.1) * 2.0 / 3.0);
                window.cut([start, toward(start), toward(p), p], lines);
            }
            [c1, c2, p] => window.cut([start, map(c1), map(c2), map(p)], lines),
            _ => lines.extend(points.iter().map(|p| map(*p))),
        }
    }
    all
}

fn middle(a: Xy, b: Xy) -> Xy {
    (f64::midpoint(a.0, b.0), f64::midpoint(a.1, b.1))
}

impl Window {
    /// The window of `target` for lines that reach `reach` px.
    fn of(target: &PixmapMut<'_>, reach: f64) -> Window {
        let out = MARGIN + reach;
        let (width, height) = (f64::from(target.width()), f64::from(target.height()));
        Window([-out, -out, width + out, height + out])
    }

    /// How far `p` is inside side `side` (0 to 3: left, top, right, bottom).
    fn inside(&self, side: usize, p: Xy) -> f64 {
        let v = if side.is_multiple_of(2) { p.0 } else { p.1 };
        if side < 2 {
            v - self.0[side]
        } else {
            self.0[side] - v
        }
    }

    /// True if all `points` are beyond one side: a curve with these control points
    /// does not touch the window, and any line from its start to its end winds
    /// around the window like the curve.
    fn is_beside(&self, points: &[Xy]) -> bool {
        (0..4).any(|side| points.iter().all(|p| self.inside(side, *p) < 0.0))
    }

    /// Adds the lines of a cubic curve to `lines`, which ends with its start.
    fn cut(&self, curve: [Xy; 4], lines: &mut Vec<Xy>) {
        let mut rest = vec![(curve, 0)];
        while let Some(([a, b, c, d], halvings)) = rest.pop() {
            // The distance of the curve from the line is at most 3/4 of the largest
            // second difference of the control points.
            let bend =
                |a: Xy, b: Xy, c: Xy| (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1) * 0.75;
            // (Written so that a curve with a NaN counts as flat.)
            let bent = bend(a, b, c) > FLATNESS || bend(b, c, d) > FLATNESS;
            if !bent || halvings >= MAX_HALVINGS || self.is_beside(&[a, b, c, d]) {
                lines.push(d);
                continue;
            }
            let (ab, bc, cd) = (middle(a, b), middle(b, c), middle(c, d));
            let (abc, bcd) = (middle(ab, bc), middle(bc, cd));
            let half = middle(abc, bcd);
            rest.push(([half, bcd, cd, d], halvings + 1));
            rest.push(([a, ab, abc, half], halvings + 1));
        }
    }

    /// The part of a polygon in the window (Sutherland and Hodgman 1974). The lines
    /// that it adds are on the sides of the window.
    fn clip_polygon(&self, mut points: Vec<Xy>) -> Vec<Xy> {
        for side in 0..4 {
            let Some(&last) = points.last() else {
                break;
            };
            let mut clipped = Vec::with_capacity(points.len() + 4);
            let mut from = last;
            for &to in &points {
                let (a, b) = (self.inside(side, from), self.inside(side, to));
                if (a < 0.0) != (b < 0.0) {
                    clipped.push(self.crossing(side, (from, a), (to, b)));
                }
                if b >= 0.0 {
                    clipped.push(to);
                }
                from = to;
            }
            points = clipped;
        }
        points
    }

    /// The point where the line from `a` to `b` crosses `side`; with each point, how
    /// far it is inside.
    fn crossing(&self, side: usize, (a, da): (Xy, f64), (b, db): (Xy, f64)) -> Xy {
        let t = da / (da - db);
        let at = |a: f64, b: f64| a * (1.0 - t) + b * t;
        // One coordinate is that of the side, without a rounding error.
        if side.is_multiple_of(2) {
            (self.0[side], at(a.1, b.1))
        } else {
            (at(a.0, b.0), self.0[side])
        }
    }

    /// The pieces of an open line through `points` in the window.
    fn clip_lines(&self, points: &[Xy]) -> Vec<Vec<Xy>> {
        let mut pieces: Vec<Vec<Xy>> = Vec::new();
        for (&from, &to) in points.iter().zip(points.iter().skip(1)) {
            let Some((a, b)) = self.clip_line(from, to) else {
                continue;
            };
            match pieces.last_mut() {
                Some(piece) if piece.last() == Some(&a) => piece.push(b),
                _ => pieces.push(vec![a, b]),
            }
        }
        pieces
    }

    fn clip_line(&self, mut a: Xy, mut b: Xy) -> Option<(Xy, Xy)> {
        for side in 0..4 {
            let (da, db) = (self.inside(side, a), self.inside(side, b));
            if da < 0.0 && db < 0.0 {
                return None;
            }
            if da < 0.0 {
                a = self.crossing(side, (a, da), (b, db));
            } else if db < 0.0 {
                b = self.crossing(side, (a, da), (b, db));
            }
        }
        Some((a, b))
    }
}

#[cfg(test)]
mod tests {
    use tiny_skia::{Color, GradientStop, LinearGradient, Pixmap, SpreadMode};

    use super::*;

    const RULES: [FillRule; 2] = [FillRule::Winding, FillRule::EvenOdd];

    /// Numbers from -1 to 1.
    fn random(state: &mut u64) -> f32 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        ((*state >> 20) % 20_001) as f32 / 10_000.0 - 1.0
    }

    /// A path with some points up to `far` and some near the target.
    fn random_path(seed: u64, far: f32) -> Path {
        let mut state = seed * 7919 + 13;
        let mut pb = PathBuilder::new();
        let mut point = || {
            let near = random(&mut state) <= 0.0;
            let size = if near { 200.0 } else { far };
            Point::from_xy(random(&mut state) * size, random(&mut state) * size)
        };
        let start = point();
        pb.move_to(start.x, start.y);
        for i in 0..5 {
            let [p, q, r] = [point(), point(), point()];
            match (seed + i) % 3 {
                0 => pb.line_to(p.x, p.y),
                1 => pb.quad_to(p.x, p.y, q.x, q.y),
                _ => pb.cubic_to(p.x, p.y, q.x, q.y, r.x, r.y),
            }
        }
        pb.close();
        pb.finish().unwrap()
    }

    fn paint() -> Paint<'static> {
        let stops = vec![
            GradientStop::new(0.0, Color::from_rgba8(255, 0, 0, 255)),
            GradientStop::new(1.0, Color::from_rgba8(0, 0, 255, 255)),
        ];
        let (from, to) = (Point::from_xy(0.0, 0.0), Point::from_xy(90.0, 50.0));
        Paint {
            shader: LinearGradient::new(
                from,
                to,
                stops,
                SpreadMode::Reflect,
                Transform::identity(),
            )
            .unwrap(),
            ..Paint::default()
        }
    }

    /// Draws `path` the usual way and clipped, and counts the pixels that differ by
    /// more than an anti-aliased edge can.
    fn differences(path: &Path, rule: FillRule) -> usize {
        let ts = Transform::from_row(0.9, 0.2, -0.1, 1.1, 30.0, 20.0);
        let mut usual = Pixmap::new(120, 90).unwrap();
        let mut clipped = usual.clone();
        usual.fill_path(path, &paint(), rule, ts, None);
        let window = Window::of(&clipped.as_mut(), 0.0);
        let mut pb = PathBuilder::new();
        for (points, _) in subpaths(path, ts, &window) {
            push(&mut pb, &window.clip_polygon(points), true);
        }
        if let Some(p) = pb.finish() {
            let paint = in_target(&paint(), ts);
            clipped.fill_path(&p, &paint, rule, Transform::identity(), None);
        }
        let pairs = usual.data().chunks(4).zip(clipped.data().chunks(4));
        pairs
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 64))
            .count()
    }

    #[test]
    fn the_clipped_path_draws_the_same_pixels() {
        for seed in 1..200 {
            for rule in RULES {
                for far in [200.0, 3000.0] {
                    let count = differences(&random_path(seed, far), rule);
                    assert!(count <= 12, "seed {seed}, {far}: {count} pixels differ");
                }
            }
        }
    }

    #[test]
    fn far_paths_draw_without_a_panic() {
        for exponent in 7..30 {
            for seed in 1..60 {
                let path = random_path(seed, 10f32.powi(exponent));
                let mut target = Pixmap::new(64, 50).unwrap();
                let ts = Transform::from_translate(20.0, 10.0);
                for rule in RULES {
                    fill_path(&mut target.as_mut(), &path, &paint(), rule, ts, None);
                }
                for width in [0.5, 6.0, 1e9] {
                    let stroke = Stroke {
                        width,
                        ..Stroke::default()
                    };
                    stroke_path(&mut target.as_mut(), &path, &paint(), &stroke, ts, None);
                }
            }
        }
    }

    #[test]
    fn the_edge_of_a_huge_circle_is_where_it_should_be() {
        // Its top is at y = 20, and it is flat there.
        let circle = PathBuilder::from_circle(0.0, 1.0, 1.0).unwrap();
        let ts = Transform::from_row(1e12, 0.0, 0.0, 1e12, 30.0, 20.0);
        let mut target = Pixmap::new(60, 40).unwrap();
        fill_path(
            &mut target.as_mut(),
            &circle,
            &Paint::default(),
            FillRule::Winding,
            ts,
            None,
        );
        let alpha = |x, y| target.pixel(x, y).unwrap().alpha();
        assert_eq!([alpha(5, 18), alpha(30, 18), alpha(55, 18)], [0; 3]);
        assert_eq!([alpha(5, 22), alpha(30, 22), alpha(55, 22)], [255; 3]);
    }

    #[test]
    fn a_line_through_the_target_is_stroked() {
        let mut pb = PathBuilder::new();
        pb.move_to(-1e12, 20.0);
        pb.line_to(1e12, 20.0);
        let mut target = Pixmap::new(60, 40).unwrap();
        stroke_path(
            &mut target.as_mut(),
            &pb.finish().unwrap(),
            &Paint::default(),
            &Stroke {
                width: 4.0,
                ..Stroke::default()
            },
            Transform::identity(),
            None,
        );
        let alpha = |x, y| target.pixel(x, y).unwrap().alpha();
        assert_eq!([alpha(0, 19), alpha(30, 21), alpha(59, 18)], [255; 3]);
        assert_eq!([alpha(0, 16), alpha(30, 23)], [0; 2]);
    }
}
