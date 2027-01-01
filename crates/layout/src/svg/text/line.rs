//! The path of a `<textPath>` as a line that text goes along (SVG 2 §11.8,
//! <https://svgwg.org/svg2-draft/text.html#TextPathElement>).
//!
//! Measured in Chrome 159: the subpaths follow each other without the gaps; a closed
//! path has an end, where the text stops too; `side="right"` goes the other way.

use std::sync::Arc;

use crate::geom::{Matrix, Point};
use crate::svg::path::{PathSegment, SvgPath};

/// A point in `f64`.
type Xy = (f64, f64);

/// The chords that a curve is measured with.
const CHORDS: u32 = 64;

/// A path that knows its length.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TextLine {
    pieces: Arc<[Piece]>,
    length: f64,
    reversed: bool,
}

/// A line or a curve of a path. The points of a line are the first and the last,
/// those of a curve all.
#[derive(Clone, Debug, PartialEq)]
struct Piece {
    points: [Xy; 4],
    /// 1, 2 or 3: a line, a quadratic or a cubic curve.
    degree: u8,
    /// The length of the path before it.
    before: f64,
    length: f64,
}

/// A place on a path.
#[derive(Clone, Copy, Debug)]
pub(super) struct OnLine {
    pub(super) point: Xy,
    /// The direction there, of length 1.
    pub(super) along: Xy,
    /// True if that is against the direction of the path.
    reversed: bool,
}

impl OnLine {
    /// The angle of the direction in degrees: from -180 to 180 along the path, and from 0
    /// to 360 against it (measured in Chrome 159).
    pub(super) fn degrees(&self) -> f64 {
        let (x, y) = self.along;
        if self.reversed {
            (-y).atan2(-x).to_degrees() + 180.0
        } else {
            y.atan2(x).to_degrees()
        }
    }
}

impl TextLine {
    /// The line of `path` with the transform `matrix`; `None` without a length.
    pub(super) fn new(path: Arc<SvgPath>, matrix: &Matrix, reversed: bool) -> Option<TextLine> {
        let path = if *matrix == Matrix::IDENTITY {
            path
        } else {
            Arc::new(path.transformed(matrix)?)
        };
        let mut pieces: Vec<Piece> = Vec::new();
        let mut before = 0.0;
        let mut add = |points: [Xy; 4], degree: u8| {
            let mut piece = Piece {
                points,
                degree,
                before,
                length: 0.0,
            };
            piece.length = piece.measure();
            if piece.length > 0.0 && piece.length.is_finite() {
                before += piece.length;
                pieces.push(piece);
            }
        };
        let xy = |p: Point| (f64::from(p.x), f64::from(p.y));
        let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
        for segment in path.segments() {
            match *segment {
                PathSegment::MoveTo(p) => {
                    at = xy(p);
                    start = at;
                }
                PathSegment::LineTo(p) => {
                    add([at, at, at, xy(p)], 1);
                    at = xy(p);
                }
                PathSegment::QuadTo(c, p) => {
                    add([at, xy(c), xy(c), xy(p)], 2);
                    at = xy(p);
                }
                PathSegment::CubicTo(c, d, p) => {
                    add([at, xy(c), xy(d), xy(p)], 3);
                    at = xy(p);
                }
                PathSegment::Close => {
                    add([at, at, at, start], 1);
                    at = start;
                }
            }
        }
        (before > 0.0 && before.is_finite()).then(|| TextLine {
            pieces: Arc::from(pieces),
            length: before,
            reversed,
        })
    }

    pub(super) fn length(&self) -> f64 {
        self.length
    }

    /// The place at `distance` along the line; `None` outside of it.
    pub(super) fn at(&self, distance: f64) -> Option<OnLine> {
        if !(0.0..=self.length).contains(&distance) {
            return None;
        }
        if !self.reversed {
            return self.forward(distance);
        }
        let OnLine { point, along, .. } = self.forward(self.length - distance)?;
        Some(OnLine {
            point,
            along: (-along.0, -along.1),
            reversed: true,
        })
    }

    /// The point where the line ends.
    pub(super) fn end(&self) -> Option<Xy> {
        self.at(self.length).map(|end| end.point)
    }

    fn forward(&self, distance: f64) -> Option<OnLine> {
        let next = self.pieces.partition_point(|p| p.before <= distance);
        let piece = self.pieces.get(next.saturating_sub(1))?;
        Some(piece.at(distance - piece.before))
    }
}

impl Piece {
    fn point(&self, t: f64) -> Xy {
        let [start, first, second, end] = self.points;
        match self.degree {
            1 => lerp(start, end, t),
            2 => lerp(lerp(start, first, t), lerp(first, end, t), t),
            _ => {
                let middle = lerp(first, second, t);
                let (from, to) = (lerp(start, first, t), lerp(second, end, t));
                lerp(lerp(from, middle, t), lerp(middle, to, t), t)
            }
        }
    }

    /// The ends of the chords.
    fn steps(&self) -> u32 {
        if self.degree == 1 { 1 } else { CHORDS }
    }

    fn measure(&self) -> f64 {
        let steps = self.steps();
        let mut from = self.point(0.0);
        let mut length = 0.0;
        for step in 1..=steps {
            let to = self.point(f64::from(step) / f64::from(steps));
            length += distance(from, to);
            from = to;
        }
        length
    }

    /// The place at `along` from the start of the piece.
    fn at(&self, along: f64) -> OnLine {
        let steps = self.steps();
        let mut left = along;
        let mut from = self.point(0.0);
        let mut last = OnLine {
            point: from,
            along: (1.0, 0.0),
            reversed: false,
        };
        for step in 1..=steps {
            let to = self.point(f64::from(step) / f64::from(steps));
            let chord = distance(from, to);
            if chord > 0.0 {
                let direction = ((to.0 - from.0) / chord, (to.1 - from.1) / chord);
                let part = (left / chord).clamp(0.0, 1.0);
                let t = (f64::from(step - 1) + part) / f64::from(steps);
                last = OnLine {
                    point: lerp(from, to, part),
                    along: self.tangent(t).unwrap_or(direction),
                    reversed: false,
                };
                if left <= chord {
                    return last;
                }
                left -= chord;
            }
            from = to;
        }
        last
    }

    /// The direction at `t`, from the derivative; `None` where that is 0.
    fn tangent(&self, t: f64) -> Option<Xy> {
        let [start, first, second, end] = self.points;
        let way = |from: Xy, to: Xy| (to.0 - from.0, to.1 - from.1);
        let tangent = match self.degree {
            1 => way(start, end),
            2 => lerp(way(start, first), way(first, end), t),
            _ => {
                let middle = way(first, second);
                lerp(
                    lerp(way(start, first), middle, t),
                    lerp(middle, way(second, end), t),
                    t,
                )
            }
        };
        let length = tangent.0.hypot(tangent.1);
        (length > 1e-9).then(|| (tangent.0 / length, tangent.1 / length))
    }
}

fn distance(a: Xy, b: Xy) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// The point at `t` between `a` and `b`.
fn lerp(a: Xy, b: Xy, t: f64) -> Xy {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::svg::path::path_from_data;

    fn line(data: &str, reversed: bool) -> TextLine {
        let path = path_from_data(data).map(Arc::new);
        path.and_then(|p| TextLine::new(p, &Matrix::IDENTITY, reversed))
            .unwrap_or_else(|| panic!("{data} has a length"))
    }

    #[test]
    fn subpaths_follow_each_other() {
        let line = line("M0 0 H10 M100 0 V20 Z", false);
        assert_eq!(line.length(), 50.0);
        let at = |d| line.at(d).map(|p| (p.point, p.along));
        assert_eq!(at(5.0), Some(((5.0, 0.0), (1.0, 0.0))));
        assert_eq!(at(15.0), Some(((100.0, 5.0), (0.0, 1.0))));
        assert_eq!(at(40.0), Some(((100.0, 10.0), (0.0, -1.0))));
        assert_eq!(at(-1.0), None);
        assert_eq!(at(50.1), None);
        assert_eq!(line.end(), Some((100.0, 0.0)));
    }

    #[test]
    fn the_right_side_goes_back() {
        let line = line("M0 0 H10", true);
        let at = line.at(2.0).map(|p| (p.point, p.along, p.degrees()));
        assert_eq!(at, Some(((8.0, 0.0), (-1.0, 0.0), 180.0)));
    }

    #[test]
    fn a_curve_has_its_tangent() {
        let line = line("M0 0 C0 10 10 10 10 0", false);
        let middle = line.at(line.length() / 2.0).map(|p| (p.point, p.along));
        let Some(((x, y), (dx, dy))) = middle else {
            panic!("the middle is on the curve");
        };
        assert!((x - 5.0).abs() < 1e-3 && (y - 7.5).abs() < 1e-3, "{x} {y}");
        assert!((dx - 1.0).abs() < 1e-3 && dy.abs() < 1e-3, "{dx} {dy}");
    }
}
