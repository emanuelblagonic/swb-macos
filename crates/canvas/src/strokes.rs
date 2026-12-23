//! The stroke members of the 2D context: `stroke()` and `strokeRect()`
//! (HTML "drawing paths to the canvas" and "drawing rectangles to the
//! bitmap", <https://html.spec.whatwg.org/multipage/canvas.html#dom-context-2d-stroke>,
//! <https://html.spec.whatwg.org/multipage/canvas.html#dom-context-2d-strokerect>;
//! ADR 0052).
//!
//! A stroke of device width above one pixel fills its outline
//! ([`crate::stroke`]) with the non-zero rule, through the rasterizer of
//! `fill()`; a thinner one is a hairline ([`crate::hairline`]). Both paint in
//! `strokeStyle` with the global alpha, the composite operation and the clip,
//! as a fill does. The work (the pieces, the outline's points and the
//! rasterization) counts in the task's budget, and the memory of the
//! outline's edges and of a hairline's coverage in the document's.

use crate::Canvas;
use crate::coverage::Shape;
use crate::hairline;
use crate::layer::{self, Extent};
use crate::path::Path;
use crate::raster::FillRule;
use crate::stroke::{self, LineJoin, Mode};

impl Canvas {
    /// `setLineDash(segments)` ([`crate::LineStyle`]; the list's memory
    /// counts in the document's budget while a state holds it).
    pub fn set_line_dash(&mut self, segments: &[f64]) {
        self.state.line.set_dash(segments, &self.budget);
    }

    /// `stroke()`: the current path in the stroke style (the path stays).
    pub fn stroke(&mut self) {
        if self.has_effects() {
            let extent = self.stroked(self.path.extent());
            self.with_effects(extent, true, &mut Canvas::stroke);
            return;
        }
        let path = std::mem::take(&mut self.path);
        self.stroke_path(&path, false);
        self.path = path;
    }

    /// `strokeRect(x, y, w, h)`: the outline of the rectangle, without
    /// touching the current path. A negative size runs the other way (the
    /// same outline; measured: the dashes still start at the top left
    /// corner and run to the right); a non-finite number draws nothing; a
    /// rectangle with one side of 0 is a closed line (joins at its ends, no
    /// caps), both 0 draw nothing (measured).
    pub fn stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        if self.has_effects() {
            let extent = self.stroked(self.rect_extent(x, y, w, h));
            self.with_effects(extent, false, &mut |c| c.stroke_rect(x, y, w, h));
            return;
        }
        if ![x, y, w, h].iter().all(|v| v.is_finite()) || (w == 0.0 && h == 0.0) {
            return;
        }
        let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
        let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
        let corners = [
            self.device(x, y),
            self.device(x + w, y),
            self.device(x + w, y + h),
            self.device(x, y + h),
        ];
        let [Some(a), Some(b), Some(c), Some(d)] = corners else {
            return;
        };
        let mut path = Path::default();
        path.rect([a, b, c, d]);
        self.stroke_path(&path, true);
    }

    /// `extent` grown by the farthest that a stroke of the current line
    /// styles reaches from its path (a miter or a square cap).
    pub(crate) fn stroked(&self, extent: Option<Extent>) -> Option<Extent> {
        let line = &self.state.line;
        let factor = match line.join {
            LineJoin::Miter => line.miter_limit().max(std::f64::consts::SQRT_2),
            LineJoin::Round | LineJoin::Bevel => std::f64::consts::SQRT_2,
        };
        let m = self.state.transform;
        // No unit vector gets longer than this under the matrix.
        let scale = m.a.hypot(m.b).hypot(m.c.hypot(m.d));
        extent.map(|e| layer::grown(e, line.width() / 2.0 * factor * scale))
    }

    /// Strokes `path` (device space) with the line styles and the stroke
    /// style of the state. `rect`: the stroke of `strokeRect`, which is a
    /// hairline only below a device width of 1 (measured: a width of 1 fills
    /// the outline there, and is a hairline in `stroke()`).
    pub(crate) fn stroke_path(&mut self, path: &Path, rect: bool) {
        if self.bitmap.is_none() || self.budget.exhausted() {
            return;
        }
        let (x0, y0, x1, y1) = self.clip_bounds();
        let region = (f64::from(x0), f64::from(y0), f64::from(x1), f64::from(y1));
        let budget = self.budget.clone();
        let mut spend = |work| budget.spend_work(work);
        let style = self.state.stroke.clone();
        let line = &self.state.line;
        match stroke::mode(line, &self.state.transform, rect) {
            Mode::Nothing => {}
            Mode::Outline(pen) => {
                let limit = budget.work_left();
                let Some(outline) = stroke::outline(path, line, &pen, region, limit, &mut spend)
                else {
                    return;
                };
                let Ok((coverage, _)) = self.coverage_of(&outline, FillRule::NonZero) else {
                    return;
                };
                let shape = coverage.map_or(Shape::Empty, Shape::Map);
                self.paint_shape(&shape, &style, 256);
            }
            Mode::Hairline(pen, scale) => {
                let Some(extent) = hairline::extent(path, (x0, y0, x1, y1)) else {
                    return;
                };
                let bytes = u64::from(extent.2 - extent.0) * u64::from(extent.3 - extent.1);
                if !budget.reserve_bytes(bytes) {
                    budget.note_skipped("a hairline stroke: the memory of the canvases is used up");
                    return;
                }
                let limit = budget.work_left();
                let coverage = hairline::coverage(path, line, &pen, extent, limit, &mut spend);
                if let Some(coverage) = coverage {
                    self.paint_shape(&Shape::Map(coverage), &style, scale);
                }
                budget.release_bytes(bytes);
            }
        }
    }
}
