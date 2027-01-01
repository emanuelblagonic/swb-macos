//! Where the outlines of glyphs are in a band of rows: an underline leaves a gap there
//! (`text-decoration-skip-ink`, CSS Text Decoration 4 §2.10,
//! <https://drafts.csswg.org/css-text-decor-4/#text-decoration-skip-ink-property>).

use std::collections::HashMap;

use crate::raster::OutlineSegment;
use crate::{FontId, GlyphId};

/// The answers that are kept: each is asked for again in each frame.
const MAX_KEPT: usize = 16_384;

/// A curve is measured as this number of lines.
const LINES_OF_A_CURVE: u8 = 16;

/// A glyph of a font at a size, and the band: its top and its bottom.
type Key = (FontId, GlyphId, [u32; 3]);

/// The columns of glyphs in bands. (A font id never changes its font, so nothing goes stale.)
#[derive(Debug, Default)]
pub(crate) struct InkCache {
    kept: HashMap<Key, Option<(f32, f32)>>,
}

impl InkCache {
    /// The answer for a glyph, which `find` makes if it is not known.
    pub(crate) fn get(
        &mut self,
        (font, glyph, size): (FontId, GlyphId, f32),
        band: (f32, f32),
        find: impl FnOnce() -> Option<(f32, f32)>,
    ) -> Option<(f32, f32)> {
        let key = (font, glyph, [size, band.0, band.1].map(f32::to_bits));
        if let Some(&known) = self.kept.get(&key) {
            return known;
        }
        if self.kept.len() >= MAX_KEPT {
            self.kept.clear();
        }
        let found = find();
        self.kept.insert(key, found);
        found
    }
}

/// The leftmost and the rightmost point of `outline` between the rows `top` and `bottom`.
/// An outline that only touches the band is not in it.
pub fn columns_in_band(
    outline: &[OutlineSegment],
    (top, bottom): (f32, f32),
) -> Option<(f32, f32)> {
    let mut found: Option<(f32, f32)> = None;
    let mut line = |from: (f32, f32), to: (f32, f32)| {
        let ((x0, y0), (x1, y1)) = if from.1 <= to.1 {
            (from, to)
        } else {
            (to, from)
        };
        if y1 <= top || y0 >= bottom {
            return;
        }
        let at = |y: f32| x0 + (x1 - x0) * ((y - y0) / (y1 - y0));
        let start = if y0 < top { at(top) } else { x0 };
        let end = if y1 > bottom { at(bottom) } else { x1 };
        let (left, right) = found.unwrap_or((start, start));
        found = Some((left.min(start).min(end), right.max(start).max(end)));
    };
    let (mut start, mut pen) = ((0.0, 0.0), (0.0, 0.0));
    for segment in outline {
        match *segment {
            OutlineSegment::MoveTo(x, y) => {
                line(pen, start);
                start = (x, y);
                pen = start;
            }
            OutlineSegment::LineTo(x, y) => {
                line(pen, (x, y));
                pen = (x, y);
            }
            OutlineSegment::QuadTo(x1, y1, x, y) => {
                let from = pen;
                for i in 1..=LINES_OF_A_CURVE {
                    let t = f32::from(i) / f32::from(LINES_OF_A_CURVE);
                    let u = 1.0 - t;
                    let along = |a: f32, b: f32, c: f32| u * u * a + 2.0 * u * t * b + t * t * c;
                    let to = (along(from.0, x1, x), along(from.1, y1, y));
                    line(pen, to);
                    pen = to;
                }
            }
            OutlineSegment::CubicTo(x1, y1, x2, y2, x, y) => {
                let from = pen;
                for i in 1..=LINES_OF_A_CURVE {
                    let t = f32::from(i) / f32::from(LINES_OF_A_CURVE);
                    let u = 1.0 - t;
                    let along = |a: f32, b: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                    };
                    let to = (along(from.0, x1, x2, x), along(from.1, y1, y2, y));
                    line(pen, to);
                    pen = to;
                }
            }
            OutlineSegment::Close => {
                line(pen, start);
                pen = start;
            }
        }
    }
    line(pen, start);
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use OutlineSegment::{Close, CubicTo, LineTo, MoveTo, QuadTo};

    #[test]
    fn the_columns_of_shapes_in_a_band() {
        // A triangle with its tip 10 below the baseline.
        let tip = [
            MoveTo(0.0, 0.0),
            LineTo(20.0, 0.0),
            LineTo(10.0, 10.0),
            Close,
        ];
        assert_eq!(columns_in_band(&tip, (5.0, 20.0)), Some((5.0, 15.0)));
        assert_eq!(columns_in_band(&tip, (0.0, 2.0)), Some((0.0, 20.0)));
        assert_eq!(columns_in_band(&tip, (10.0, 20.0)), None);
        assert_eq!(columns_in_band(&tip, (-5.0, 0.0)), None);
        // Without `Close` too.
        assert_eq!(columns_in_band(&tip[..3], (5.0, 20.0)), Some((5.0, 15.0)));
        // Two stems count as one.
        let stem = |x: f32| {
            [
                MoveTo(x, -10.0),
                LineTo(x + 2.0, -10.0),
                LineTo(x + 2.0, 9.0),
                LineTo(x, 9.0),
                Close,
            ]
        };
        let stems = [stem(1.0), stem(11.0)].concat();
        assert_eq!(columns_in_band(&stems, (1.0, 2.0)), Some((1.0, 13.0)));
        assert_eq!(columns_in_band(&[], (1.0, 2.0)), None);
    }

    #[test]
    fn the_columns_of_curves_in_a_band() {
        let near = |found: Option<(f32, f32)>, (left, right): (f32, f32)| {
            let (l, r) = found.unwrap();
            assert!(
                (l - left).abs() < 0.1 && (r - right).abs() < 0.1,
                "{l} to {r}"
            );
        };
        // A parabola that is 10 deep: at a depth of 5 it is 20 / sqrt(2) wide.
        let bowl = [MoveTo(0.0, 0.0), QuadTo(10.0, 20.0, 20.0, 0.0)];
        near(columns_in_band(&bowl, (5.0, 20.0)), (2.93, 17.07));
        let same = [
            MoveTo(0.0, 0.0),
            CubicTo(20.0 / 3.0, 40.0 / 3.0, 40.0 / 3.0, 40.0 / 3.0, 20.0, 0.0),
        ];
        near(columns_in_band(&same, (5.0, 20.0)), (2.93, 17.07));
    }
}
