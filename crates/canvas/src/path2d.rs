//! `Path2D` and `roundRect` (HTML "path objects",
//! <https://html.spec.whatwg.org/multipage/canvas.html#path2d-objects>; ADR
//! 0071): a `Path2D` keeps its calls in user space ([`PathCommand`]) and is
//! built in device space under the transform of the context that uses it.

#![allow(
    clippy::many_single_char_names,
    reason = "the names of the standard: x, y, w, h, m"
)]

use std::f64::consts::{FRAC_PI_2, PI};

use crate::path::Path;
use crate::raster::{self, FillRule};
use crate::stroke;
use crate::{Canvas, Matrix, NegativeRadius};

/// The most commands of one `Path2D`; further ones are dropped.
pub const MAX_PATH_COMMANDS: usize = 1 << 20;

/// The work of replaying one command.
const COMMAND_WORK: u64 = 8;

/// The corner radii of a `roundRect` after the standard's normalization:
/// top left, top right, bottom right, bottom left, as `(x, y)`.
pub type Radii = [(f64, f64); 4];

/// One call of a path method.
#[derive(Clone, Debug, PartialEq)]
pub enum PathCommand {
    /// `moveTo`.
    MoveTo(f64, f64),
    /// `lineTo`.
    LineTo(f64, f64),
    /// `closePath`.
    Close,
    /// `rect`.
    Rect(f64, f64, f64, f64),
    /// `quadraticCurveTo`.
    Quad(f64, f64, f64, f64),
    /// `bezierCurveTo`.
    Cubic(f64, f64, f64, f64, f64, f64),
    /// `ellipse` (and `arc`): center, radii, rotation, angles,
    /// counterclockwise.
    Ellipse((f64, f64), (f64, f64), f64, (f64, f64), bool),
    /// `arcTo`: two points and the radius.
    ArcTo((f64, f64), (f64, f64), f64),
    /// `roundRect`.
    RoundRect((f64, f64, f64, f64), Radii),
    /// `addPath`: the commands up to the matching [`PathCommand::Pop`] under
    /// this matrix.
    Push(Matrix),
    /// The end of an added path.
    Pop,
}

/// The commands of a `Path2D`.
#[derive(Clone, Debug, Default)]
pub struct Path2d {
    commands: Vec<PathCommand>,
    /// True once a command past the limit was dropped (logged once per path).
    overflowed: bool,
}

impl Path2d {
    /// An empty path.
    pub fn new() -> Path2d {
        Path2d::default()
    }

    /// The commands.
    pub fn commands(&self) -> &[PathCommand] {
        &self.commands
    }

    /// Adds a command; dropped past [`MAX_PATH_COMMANDS`].
    pub fn push(&mut self, command: PathCommand) {
        if self.commands.len() >= MAX_PATH_COMMANDS {
            if !self.overflowed {
                self.overflowed = true;
                log::warn!(
                    "a Path2D has more than {MAX_PATH_COMMANDS} commands: the rest is dropped"
                );
            }
            return;
        }
        self.commands.push(command);
    }

    /// True if `addPath` of `other_len` commands would pass the limit (the
    /// caller checks this before it makes the path unique: no copy of a
    /// full path for a call that adds nothing).
    pub fn add_path_overflows(&self, other_len: usize) -> bool {
        self.commands.len() + other_len + 2 > MAX_PATH_COMMANDS
    }

    /// `addPath(other, transform)`: the commands of `other` under `m`.
    /// Nothing if the result would be longer than the limit.
    pub fn add_path(&mut self, other: &[PathCommand], m: &Matrix) {
        if !m.is_finite() || other.is_empty() {
            return;
        }
        if self.add_path_overflows(other.len()) {
            if !self.overflowed {
                self.overflowed = true;
                log::warn!("a Path2D is too long for addPath()");
            }
            return;
        }
        self.commands.push(PathCommand::Push(*m));
        self.commands.extend_from_slice(other);
        self.commands.push(PathCommand::Pop);
    }

    /// The bytes of the commands.
    pub fn heap_bytes(&self) -> usize {
        self.commands.capacity() * size_of::<PathCommand>()
    }
}

/// The corner radii of `roundRect` from the list of 1 to 4 radii.
pub fn corner_radii(list: &[(f64, f64)]) -> Option<Radii> {
    Some(match *list {
        [a] => [a; 4],
        [a, b] => [a, b, a, b],
        [a, b, c] => [a, b, c, b],
        [a, b, c, d] => [a, b, c, d],
        _ => return None,
    })
}

impl Canvas {
    /// `roundRect(x, y, w, h, radii)` with radii that are not negative.
    /// Nothing for a number that is not finite.
    pub fn round_rect(&mut self, (x, y, w, h): (f64, f64, f64, f64), radii: Radii) {
        let finite = [x, y, w, h].iter().all(|v| v.is_finite())
            && radii.iter().all(|r| r.0.is_finite() && r.1.is_finite());
        if !finite || self.budget.exhausted() {
            return;
        }
        // HTML: the radii are scaled down together when two of them on a
        // side are longer than the side.
        let [tl, tr, br, bl] = radii;
        let scale = [
            (w.abs(), tl.0 + tr.0),
            (w.abs(), bl.0 + br.0),
            (h.abs(), tl.1 + bl.1),
            (h.abs(), tr.1 + br.1),
        ]
        .into_iter()
        .filter(|&(_, sum)| sum > 0.0)
        .map(|(side, sum)| side / sum)
        .fold(1.0f64, f64::min);
        let [tl, tr, br, bl] = [tl, tr, br, bl].map(|r| (r.0 * scale, r.1 * scale));
        // A negative width or height mirrors the corners.
        let sx = if w < 0.0 { -1.0 } else { 1.0 };
        let sy = if h < 0.0 { -1.0 } else { 1.0 };
        let corner = |canvas: &mut Canvas, (cx, cy): (f64, f64), r: (f64, f64), from: f64| {
            if r.0 <= 0.0 || r.1 <= 0.0 {
                canvas.line_to(cx, cy);
                return;
            }
            let center = (cx, cy);
            let angle = |t: f64| (sy * t.sin()).atan2(sx * t.cos());
            let _ = canvas.ellipse(
                center,
                r,
                0.0,
                (angle(from), angle(from + FRAC_PI_2)),
                sx * sy < 0.0,
            );
        };
        self.move_to(x + sx * tl.0, y);
        self.line_to(x + w - sx * tr.0, y);
        if tr.0 > 0.0 && tr.1 > 0.0 {
            corner(self, (x + w - sx * tr.0, y + sy * tr.1), tr, -FRAC_PI_2);
        } else {
            self.line_to(x + w, y);
        }
        self.line_to(x + w, y + h - sy * br.1);
        if br.0 > 0.0 && br.1 > 0.0 {
            corner(self, (x + w - sx * br.0, y + h - sy * br.1), br, 0.0);
        } else {
            self.line_to(x + w, y + h);
        }
        self.line_to(x + sx * bl.0, y + h);
        if bl.0 > 0.0 && bl.1 > 0.0 {
            corner(self, (x + sx * bl.0, y + h - sy * bl.1), bl, FRAC_PI_2);
        } else {
            self.line_to(x, y + h);
        }
        self.line_to(x, y + sy * tl.1);
        if tl.0 > 0.0 && tl.1 > 0.0 {
            corner(self, (x + sx * tl.0, y + sy * tl.1), tl, PI);
        } else {
            self.line_to(x, y);
        }
        self.close_path();
        self.move_to(x, y);
    }

    /// Applies one path command to the current path.
    fn apply_command(&mut self, command: &PathCommand) {
        match *command {
            PathCommand::MoveTo(x, y) => self.move_to(x, y),
            PathCommand::LineTo(x, y) => self.line_to(x, y),
            PathCommand::Close => self.close_path(),
            PathCommand::Rect(x, y, w, h) => self.rect(x, y, w, h),
            PathCommand::Quad(cx, cy, x, y) => self.quadratic_curve_to(cx, cy, x, y),
            PathCommand::Cubic(a, b, c, d, x, y) => self.bezier_curve_to(a, b, c, d, x, y),
            PathCommand::Ellipse(c, r, rotation, angles, ccw) => {
                let _: Result<(), NegativeRadius> = self.ellipse(c, r, rotation, angles, ccw);
            }
            PathCommand::ArcTo(p1, p2, r) => {
                let _: Result<(), NegativeRadius> = self.arc_to(p1, p2, r);
            }
            PathCommand::RoundRect(rect, radii) => self.round_rect(rect, radii),
            PathCommand::Push(_) | PathCommand::Pop => {}
        }
    }

    /// The path of `commands` in device space under the current transform.
    fn build_path(&mut self, commands: &[PathCommand]) -> Path {
        let saved = std::mem::take(&mut self.path);
        let transform = self.state.transform;
        // The paths and transforms that an added path interrupts.
        let mut outer: Vec<(Path, Matrix)> = Vec::new();
        for command in commands {
            if !self.budget.spend_work(COMMAND_WORK) {
                break;
            }
            match command {
                PathCommand::Push(m) => {
                    let current = self.state.transform;
                    outer.push((std::mem::take(&mut self.path), current));
                    self.state.transform = current.then_before(m);
                }
                PathCommand::Pop => {
                    if let Some((path, m)) = outer.pop() {
                        self.end_added_path(path);
                        self.state.transform = m;
                    }
                }
                other => self.apply_command(other),
            }
        }
        // A budget that ended inside an added path keeps the outer paths.
        while let Some((path, m)) = outer.pop() {
            self.end_added_path(path);
            self.state.transform = m;
        }
        self.state.transform = transform;
        std::mem::replace(&mut self.path, saved)
    }

    /// Puts the current path (an added path) after `outer` and makes that the
    /// current path, charging the subpaths that it moves.
    fn end_added_path(&mut self, mut outer: Path) {
        let inner = std::mem::take(&mut self.path);
        let moved = outer.append(inner) as u64;
        let _ = self.budget.spend_work(moved.saturating_mul(COMMAND_WORK));
        self.path = outer;
    }

    /// Runs `f` with the path of `commands` as the current path; the current
    /// path is as before after it.
    fn with_path<R>(&mut self, commands: &[PathCommand], f: impl FnOnce(&mut Canvas) -> R) -> R {
        let built = self.build_path(commands);
        let saved = std::mem::replace(&mut self.path, built);
        let result = f(self);
        self.path = saved;
        result
    }

    /// `fill(path, fillRule)`.
    pub fn fill_path2d(&mut self, commands: &[PathCommand], rule: FillRule) {
        self.with_path(commands, |c| c.fill(rule));
    }

    /// `stroke(path)`.
    pub fn stroke_path2d(&mut self, commands: &[PathCommand]) {
        self.with_path(commands, Canvas::stroke);
    }

    /// `clip(path, fillRule)`.
    pub fn clip_path2d(&mut self, commands: &[PathCommand], rule: FillRule) {
        self.with_path(commands, |c| c.clip(rule));
    }

    /// `isPointInPath(path, x, y, fillRule)`.
    pub fn is_point_in_path2d(
        &mut self,
        commands: &[PathCommand],
        x: f64,
        y: f64,
        rule: FillRule,
    ) -> bool {
        self.with_path(commands, |c| c.is_point_in_path(x, y, rule))
    }

    /// `isPointInStroke(path, x, y)`.
    pub fn is_point_in_stroke_path2d(&mut self, commands: &[PathCommand], x: f64, y: f64) -> bool {
        self.with_path(commands, |c| c.is_point_in_stroke(x, y))
    }

    /// `isPointInStroke(x, y)`: true if the point (canvas coordinates) is in
    /// the outline that `stroke()` would draw, with the line styles and the
    /// dashes (also under a hairline, which uses its true width).
    pub fn is_point_in_stroke(&mut self, x: f64, y: f64) -> bool {
        if !(x.is_finite() && y.is_finite()) || self.state.transform.is_singular() {
            return false;
        }
        let line = self.state.line.clone();
        let Some(pen) = stroke::PenSpace::new(&self.state.transform) else {
            return false;
        };
        let region = (x - 1.0, y - 1.0, x + 1.0, y + 1.0);
        let budget = self.budget.clone();
        let limit = budget.work_left();
        let mut spend = |work| budget.spend_work(work);
        let Some(outline) = stroke::outline(&self.path, &line, &pen, region, limit, &mut spend)
        else {
            return false;
        };
        raster::contains(&outline, (x, y), FillRule::NonZero)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentCanvasState;

    fn canvas() -> Canvas {
        Canvas::new(20, 20, false, &DocumentCanvasState::default())
    }

    #[test]
    fn a_path_is_built_under_the_transform_of_the_use() {
        let mut c = canvas();
        let path = [
            PathCommand::Rect(2.0, 2.0, 4.0, 4.0),
            PathCommand::Push(Matrix::new(1.0, 0.0, 0.0, 1.0, 10.0, 0.0)),
            PathCommand::Rect(2.0, 2.0, 4.0, 4.0),
            PathCommand::Pop,
        ];
        assert!(c.is_point_in_path2d(&path, 3.0, 3.0, FillRule::NonZero));
        assert!(c.is_point_in_path2d(&path, 13.0, 3.0, FillRule::NonZero));
        c.translate(100.0, 0.0);
        assert!(c.is_point_in_path2d(&path, 103.0, 3.0, FillRule::NonZero));
        assert!(!c.is_point_in_path2d(&path, 3.0, 3.0, FillRule::NonZero));
    }

    #[test]
    fn a_path2d_leaves_the_current_path() {
        let mut c = canvas();
        c.rect(0.0, 0.0, 5.0, 5.0);
        c.fill_path2d(&[PathCommand::Rect(8.0, 8.0, 2.0, 2.0)], FillRule::NonZero);
        assert!(c.is_point_in_path(2.0, 2.0, FillRule::NonZero));
    }

    #[test]
    fn the_stroke_test_uses_the_line_width() {
        let mut c = canvas();
        c.move_to(2.0, 10.0);
        c.line_to(18.0, 10.0);
        c.state_mut().line.set_width(4.0);
        assert!(c.is_point_in_stroke(10.0, 11.5));
        assert!(!c.is_point_in_stroke(10.0, 13.0));
    }

    /// Chromium (measured): `roundRect(20, 20, -20, -20, [10, 0, 0, 0])`
    /// rounds the corner at (20, 20).
    #[test]
    fn negative_sizes_mirror_the_radii() {
        let mut c = canvas();
        c.round_rect(
            (20.0, 20.0, -20.0, -20.0),
            [(10.0, 10.0), (0.0, 0.0), (0.0, 0.0), (0.0, 0.0)],
        );
        assert!(c.is_point_in_path(0.5, 0.5, FillRule::NonZero));
        assert!(!c.is_point_in_path(19.5, 19.5, FillRule::NonZero));
        assert!(c.is_point_in_path(19.5, 0.5, FillRule::NonZero));
        assert!(c.is_point_in_path(0.5, 19.5, FillRule::NonZero));
    }

    #[test]
    fn large_radii_are_scaled_to_the_sides() {
        let mut c = canvas();
        c.round_rect((0.0, 0.0, 20.0, 20.0), [(100.0, 100.0); 4]);
        assert!(!c.is_point_in_path(1.0, 1.0, FillRule::NonZero));
        assert!(c.is_point_in_path(10.0, 1.0, FillRule::NonZero));
    }

    #[test]
    fn a_deeply_added_path_is_built_without_copying_its_points() {
        let mut arcs = Path2d::new();
        for i in 0..1000 {
            let c = (f64::from(i % 20), 10.0);
            let arc = PathCommand::Ellipse(c, (8.0, 8.0), 0.0, (0.0, 6.3), false);
            arcs.push(arc);
        }
        for _ in 0..12_000 {
            let mut outer = Path2d::new();
            outer.add_path(arcs.commands(), &Matrix::IDENTITY);
            arcs = outer;
        }
        let mut c = canvas();
        let start = std::time::Instant::now();
        assert!(c.is_point_in_path2d(arcs.commands(), 10.0, 10.0, FillRule::NonZero));
        // With a copy at each of the 12,000 ends this takes many seconds.
        assert!(start.elapsed().as_secs() < 5);
    }

    #[test]
    fn take_bitmap_of_a_canvas_without_one_gives_none() {
        let budget = DocumentCanvasState::new(1000);
        let mut c = Canvas::new(100, 100, false, &budget);
        assert!(c.lacks_bitmap());
        assert!(c.take_bitmap().is_none());
        assert!(c.snapshot().is_none());
    }

    #[test]
    fn shared_charges_count_once_and_blank_sources_are_checked_first() {
        let budget = DocumentCanvasState::new(1 << 20);
        let pixels = budget.blank(100, 100).unwrap();
        assert_eq!(budget.used(), 0);
        let a = budget.charge_shared(&pixels).unwrap();
        let b = budget.charge_shared(&pixels).unwrap();
        assert_eq!(budget.used(), 40_000);
        drop(a);
        assert_eq!(budget.used(), 40_000);
        drop(b);
        assert_eq!(budget.used(), 0);
        assert!(budget.blank(20_000_000, 20_000_000).is_none());
        assert!(budget.blank(1000, 1000).is_none());
    }

    #[test]
    fn a_path_that_grows_by_doubling_stops_at_the_limit() {
        let mut p = Path2d::new();
        p.push(PathCommand::LineTo(1.0, 1.0));
        for _ in 0..40 {
            let copy = p.commands().to_vec();
            p.add_path(&copy, &Matrix::IDENTITY);
        }
        assert!(p.commands().len() <= MAX_PATH_COMMANDS);
    }
}
