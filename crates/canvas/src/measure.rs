//! `measureText` (HTML "text preparation algorithm" and `TextMetrics`,
//! <https://html.spec.whatwg.org/multipage/canvas.html#textmetrics>; ADR
//! 0071): the advance of the shaped text and the boxes of its glyphs, as
//! distances from the alignment point of `fillText` with the same state.
//!
//! The members are Chromium 148's (measured; `emHeightAscent` and
//! `emHeightDescent` do not exist there). The box of the ink
//! (`actualBoundingBox*`) is the union of the boxes of the glyphs, each the
//! bounds of its outline rounded out to whole pixels at the glyph's own
//! position, as Chromium takes them from the glyph bounds of its font
//! library; a glyph without ink has an empty box, which counts only when
//! no glyph has ink (then the box is the point of the last glyph). The font
//! box is the rounded ascent and descent of the primary font.

use std::collections::HashMap;

use swb_text::{FontContext, FontId, GlyphId, OutlineSegment};

use crate::Canvas;
use crate::text::{Laid, align_fraction, baseline_offset, is_rtl, lay_out, prepare};

/// The most glyph boxes that a canvas keeps.
const CACHE_ENTRIES: usize = 4096;

/// The members of `TextMetrics`; the vertical ones are relative to the
/// `textBaseline` of the call, positive up for ascents and baselines and
/// down for descents.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    /// The advance.
    pub width: f64,
    /// How far the ink reaches left of the alignment point.
    pub actual_left: f64,
    /// How far the ink reaches right of the alignment point.
    pub actual_right: f64,
    /// The top of the font box above the baseline of the call.
    pub font_ascent: f64,
    /// The bottom of the font box below it.
    pub font_descent: f64,
    /// The top of the ink above it.
    pub actual_ascent: f64,
    /// The bottom of the ink below it.
    pub actual_descent: f64,
    /// `hangingBaseline`.
    pub hanging_baseline: f64,
    /// `alphabeticBaseline`.
    pub alphabetic_baseline: f64,
    /// `ideographicBaseline`.
    pub ideographic_baseline: f64,
}

/// The box of one glyph, relative to its origin (y down), in whole pixels;
/// an empty box is a glyph without ink.
type Bounds = [f32; 4];

/// The glyph boxes by font, glyph and size.
#[derive(Debug, Default)]
pub(crate) struct BoundsCache(HashMap<(FontId, GlyphId, u32), Option<Bounds>>);

impl BoundsCache {
    fn get(&mut self, fonts: &mut FontContext, font: FontId, glyph: GlyphId, size: f32) -> Bounds {
        let key = (font, glyph, size.to_bits());
        if let Some(&found) = self.0.get(&key) {
            return found.unwrap_or([0.0; 4]);
        }
        if self.0.len() >= CACHE_ENTRIES {
            self.0.clear();
        }
        let bounds = fonts
            .glyph_outline(font, glyph, size)
            .and_then(|o| outline_bounds(&o))
            .map(|[x0, y0, x1, y1]| [x0.floor(), y0.floor(), x1.ceil(), y1.ceil()]);
        self.0.insert(key, bounds);
        bounds.unwrap_or([0.0; 4])
    }
}

/// The values of a quadratic (`[p0, c, p]`) or cubic Bezier coordinate at
/// its extrema, added to `range`.
fn extrema(range: &mut (f32, f32), p: &[f32]) {
    let mut add = |v: f32| {
        range.0 = range.0.min(v);
        range.1 = range.1.max(v);
    };
    let inside = |t: f32| t > 0.0 && t < 1.0;
    match *p {
        [a, b, c] => {
            let d = a - 2.0 * b + c;
            let t = (a - b) / d;
            if d != 0.0 && inside(t) {
                let u = 1.0 - t;
                add(u * u * a + 2.0 * u * t * b + t * t * c);
            }
        }
        [a, b, c, d] => {
            // The derivative: A t^2 + B t + C.
            let qa = -a + 3.0 * b - 3.0 * c + d;
            let qb = 2.0 * (a - 2.0 * b + c);
            let qc = b - a;
            let roots = if qa.abs() < 1e-6 {
                [-qc / qb, -1.0]
            } else {
                let s = (qb * qb - 4.0 * qa * qc).max(0.0).sqrt();
                [(-qb + s) / (2.0 * qa), (-qb - s) / (2.0 * qa)]
            };
            for t in roots.into_iter().filter(|&t| inside(t)) {
                let u = 1.0 - t;
                add(u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d);
            }
        }
        _ => {}
    }
}

/// The exact bounds `[x0, y0, x1, y1]` of an outline, `None` without
/// points.
fn outline_bounds(outline: &[OutlineSegment]) -> Option<Bounds> {
    let (mut x, mut y) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
    let mut current = (0.0, 0.0);
    let point = |x: &mut (f32, f32), y: &mut (f32, f32), p: (f32, f32)| {
        *x = (x.0.min(p.0), x.1.max(p.0));
        *y = (y.0.min(p.1), y.1.max(p.1));
    };
    for segment in outline {
        match *segment {
            OutlineSegment::MoveTo(a, b) => current = (a, b),
            OutlineSegment::LineTo(a, b) => {
                point(&mut x, &mut y, current);
                current = (a, b);
                point(&mut x, &mut y, current);
            }
            OutlineSegment::QuadTo(cx, cy, a, b) => {
                point(&mut x, &mut y, current);
                point(&mut x, &mut y, (a, b));
                extrema(&mut x, &[current.0, cx, a]);
                extrema(&mut y, &[current.1, cy, b]);
                current = (a, b);
            }
            OutlineSegment::CubicTo(c1x, c1y, c2x, c2y, a, b) => {
                point(&mut x, &mut y, current);
                point(&mut x, &mut y, (a, b));
                extrema(&mut x, &[current.0, c1x, c2x, a]);
                extrema(&mut y, &[current.1, c1y, c2y, b]);
                current = (a, b);
            }
            OutlineSegment::Close => {}
        }
    }
    (x.0 <= x.1).then_some([x.0, y.0, x.1, y.1])
}

/// True for a box without area.
fn is_empty(b: &Bounds) -> bool {
    b[2] <= b[0] || b[3] <= b[1]
}

/// The box of the ink of shaped text, relative to the pen at its start:
/// the union of the glyph boxes. Empty boxes count only if all are empty
/// (the last one is the result).
pub(crate) fn ink(fonts: &mut FontContext, cache: &mut BoundsCache, laid: &Laid) -> Option<Bounds> {
    // Without a glyph the box is the point of the pen (measured: an empty
    // text has an actual ascent of minus the baseline offset).
    let empty = laid.runs.iter().all(|r| r.glyphs.is_empty());
    let mut all: Option<Bounds> = empty.then_some([0.0; 4]);
    for run in &laid.runs {
        for g in &run.glyphs {
            let [x0, y0, x1, y1] = cache.get(fonts, run.font, g.id, run.size);
            let b = [g.x + x0, g.y + y0, g.x + x1, g.y + y1];
            all = Some(match all {
                None => b,
                Some(a) if is_empty(&b) && !is_empty(&a) => a,
                Some(a) if is_empty(&a) => b,
                Some(a) => [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ],
            });
        }
    }
    all
}

impl Canvas {
    /// `measureText(text)`. `inherited_rtl` is the element's `direction`.
    /// All zeros when the work of the task is used up.
    pub fn measure_text(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        inherited_rtl: bool,
    ) -> TextMetrics {
        let text = prepare(text);
        if !self.charge_text(&text) {
            return TextMetrics::default();
        }
        let state = self.state.text.clone();
        let laid = lay_out(fonts, &state, &text);
        let rtl = is_rtl(state.direction, inherited_rtl);
        let (box_ascent, descent) = (laid.metrics.box_ascent, laid.metrics.descent);
        let width = f64::from(laid.advance);
        let align = -width * align_fraction(state.align, rtl);
        // The baseline of the call is below the alignment point by `base`.
        let base = baseline_offset(&state, &laid.metrics);
        let mut metrics = TextMetrics {
            width,
            font_ascent: box_ascent - base,
            font_descent: descent + base,
            hanging_baseline: f64::from((box_ascent * 0.8) as f32) - base,
            alphabetic_baseline: -base,
            ideographic_baseline: -descent - base,
            ..TextMetrics::default()
        };
        if let Some([x0, y0, x1, y1]) = ink(fonts, &mut self.glyph_bounds, &laid) {
            metrics.actual_left = -(align + f64::from(x0));
            metrics.actual_right = align + f64::from(x1);
            metrics.actual_ascent = -(base + f64::from(y0));
            metrics.actual_descent = base + f64::from(y1);
        }
        metrics
    }
}
