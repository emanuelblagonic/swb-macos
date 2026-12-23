//! `drawImage()` (HTML "2D context", drawing images:
//! <https://html.spec.whatwg.org/multipage/canvas.html#dom-context-2d-drawimage>;
//! image smoothing:
//! <https://html.spec.whatwg.org/multipage/canvas.html#dom-context-2d-imagesmoothingenabled>).
//!
//! The rules are Chromium 148's, measured (probe cases `drawimage-*` and the
//! `image` tables of `composite-*` in `tools/probes/canvas-2d.json`; ADR 0051
//! section 9), not taken from any source code:
//!
//! - **The rectangles.** Negative sizes are normalized (the image is not
//!   mirrored). A source rectangle that leaves the image is clipped to it
//!   and the destination rectangle shrinks in proportion (the standard).
//!   Non-finite numbers and empty rectangles draw nothing.
//! - **The pixels that a draw covers.** Under a transform that keeps
//!   rectangles axis-aligned, the device edges of the destination rectangle
//!   are rounded half up to whole pixels and the pixels between them are
//!   covered fully (`drawImage(img, 0.5, 0.5)` draws at 1, 1): no
//!   anti-aliasing, as for the image of an `<img>`. A destination smaller
//!   than a pixel along an axis is anti-aliased there as `fillRect` is
//!   (measured: a 0.5 x 0.5 rectangle at 1, 1 covers the pixel by 63). Under
//!   a rotation or shear the coverage is the exact area of each pixel inside
//!   the transformed rectangle, as for `fillRect` (Chromium's edges differ by
//!   up to about 40 levels).
//! - **The sample of a pixel** is taken at its center, mapped back to the
//!   source: nearest (`imageSmoothingEnabled` false: the pixel under the
//!   point, with a nudge of 1/1024 source pixel to the upper left, so that a
//!   point on an edge takes the earlier pixel) or bilinear on premultiplied
//!   8-bit values with the weights of the four neighbours truncated to 1/16
//!   (`low`, the default: `floor(fraction * 16)`, the product of the two axes
//!   over 256, shifted by 8). The neighbours beyond the image edge are the
//!   edge pixels (clamped), also those beyond the source rectangle that lie
//!   inside the image. An unscaled draw whose offset is within 1/512 pixel of
//!   a whole number is a copy (Chromium snaps at about 0.001).
//! - **`imageSmoothingQuality`** `medium` and `high` apply when the image is
//!   scaled up along both axes (they equal `low` when it is scaled down):
//!   `medium` is the bilinear filter with exact weights in `f32`, rounded to
//!   even (5 of 370 pixels of the probe are a level off); `high` is the bicubic
//!   filter of Mitchell and Netravali (B = C = 1/3) on premultiplied values,
//!   clamped to 0..alpha, rounded half up (equal to the probe at scales 2 and
//!   4).
//! - **The composite.** The sampled pixel is the source of the composite
//!   operation; `globalAlpha` applies as `alpha_plan` says; partially covered
//!   pixels and the clearing of the unbounded operations are those of
//!   `fillRect`.
//!
//! The unscaled copy at a whole offset (the sprites of a game) has a path of
//! its own that copies rows; everything else samples per pixel.

use crate::composite::{self, Composite, Source};
use crate::coverage::{Axis, Shape};
use crate::{Canvas, Matrix, Quality, area, coverage, get, put, scaled};

/// How `globalAlpha` applies to an image: the source's scale and the mask
/// that scales the coverage. Chromium's results (the `image_alpha50` tables of
/// the probe, measured): the operations of the `f32` family and `source-over`
/// treat the alpha as a coverage of `round(ga * 255)` (the float family
/// matches the tables but one cell; `source-over` is off by one level in
/// 23 of 64 cells of the table), the other operations scale the premultiplied
/// source by it, rounded half up (14 of the 19 tables equal; `source-in`,
/// `source-out`, `destination-in` and `destination-atop` are off by one level
/// in a few cells).
fn alpha_plan(op: Composite, global_alpha: f64) -> (f32, u8) {
    if global_alpha >= 1.0 {
        return (1.0, 255);
    }
    if op.uses_float() || op == Composite::SourceOver {
        let a8 = ((global_alpha as f32) * 255.0 + 0.5)
            .floor()
            .clamp(0.0, 255.0) as u8;
        (1.0, a8)
    } else {
        (global_alpha as f32, 255)
    }
}

/// The nudge of a nearest-neighbour sample to the upper left, in source
/// pixels. The direction is measured (a point on an exact pixel edge takes
/// the earlier pixel); the size is chosen: any value from about 1e-9 to 1/512
/// gives the same cells in the probes. 1/1024 is exact in floating point and
/// is the constant of `image-rendering: pixelated` in `swb-paint` (ADR 0051
/// section 9).
const NUDGE: f64 = 1.0 / 1024.0;

/// An offset this close to a whole number counts as whole for an unscaled
/// draw with smoothing (measured: 0.001 snaps; the limit is chosen).
const SNAP: f64 = 1.0 / 512.0;

/// How far from a whole number a source coordinate may be and still count
/// as whole (floating-point error of the snap).
const WHOLE: f64 = 1e-9;

/// The pixels of an image source for `drawImage`: the bitmap of a canvas or
/// the decoded raster of an `<img>`.
#[derive(Clone, Copy, Debug)]
pub struct ImageSource<'a> {
    /// The width in pixels (the source rectangle's unit).
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// Premultiplied 8-bit RGBA, `width * height * 4` bytes.
    pub data: &'a [u8],
    /// False if the image is from another origin (HTML "origin-clean"):
    /// drawing it makes the canvas not origin-clean.
    pub origin_clean: bool,
}

/// The sampling filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    Nearest,
    Low,
    Medium,
    High,
}

impl Filter {
    /// The work of one pixel in units of a solid fill's pixel (measured in
    /// a release build: ADR 0051 section 8).
    fn weight(self) -> u64 {
        match self {
            Filter::Nearest => 2,
            Filter::Low => 3,
            Filter::Medium => 4,
            Filter::High => 12,
        }
    }
}

/// The source and destination rectangles after the standard's steps: the
/// source clipped to the image, the destination in proportion.
#[derive(Clone, Copy, Debug)]
struct Rects {
    /// Source origin and size.
    sx: f64,
    sy: f64,
    sw: f64,
    sh: f64,
    /// Destination origin and size (user space).
    dx: f64,
    dy: f64,
    dw: f64,
    dh: f64,
}

/// The rectangles of a call, or `None` if it draws nothing: a number that is
/// not finite, an empty rectangle, a source rectangle outside the image.
fn normalize((width, height): (u32, u32), src: [f64; 4], dst: [f64; 4]) -> Option<Rects> {
    if !src.iter().chain(&dst).all(|v| v.is_finite()) {
        return None;
    }
    let [mut sx, mut sy, mut sw, mut sh] = src;
    let [mut dx, mut dy, mut dw, mut dh] = dst;
    for (origin, size) in [(&mut sx, &mut sw), (&mut sy, &mut sh)] {
        if *size < 0.0 {
            *origin += *size;
            *size = -*size;
        }
    }
    for (origin, size) in [(&mut dx, &mut dw), (&mut dy, &mut dh)] {
        if *size < 0.0 {
            *origin += *size;
            *size = -*size;
        }
    }
    if sw == 0.0 || sh == 0.0 || dw == 0.0 || dh == 0.0 {
        return None;
    }
    // Clip the source to the image; the destination follows in proportion.
    let (w, h) = (f64::from(width), f64::from(height));
    let (cx0, cx1) = (sx.max(0.0), (sx + sw).min(w));
    let (cy0, cy1) = (sy.max(0.0), (sy + sh).min(h));
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }
    let (rx, ry) = (dw / sw, dh / sh);
    let rects = Rects {
        sx: cx0,
        sy: cy0,
        sw: cx1 - cx0,
        sh: cy1 - cy0,
        dx: dx + (cx0 - sx) * rx,
        dy: dy + (cy0 - sy) * ry,
        dw: (cx1 - cx0) * rx,
        dh: (cy1 - cy0) * ry,
    };
    let all = [
        rects.sx, rects.sy, rects.sw, rects.sh, rects.dx, rects.dy, rects.dw, rects.dh,
    ];
    (all.iter().all(|v| v.is_finite()) && rects.dw > 0.0 && rects.dh > 0.0).then_some(rects)
}

/// How a draw reads the source for a device pixel center: the inverse
/// transform followed by the map from the destination rectangle to the
/// source rectangle.
#[derive(Clone, Copy, Debug)]
struct Mapping {
    inverse: Matrix,
    /// The origin of the destination rectangle for the map (the snapped
    /// one for an unscaled draw), and the source origin.
    dx: f64,
    dy: f64,
    sx: f64,
    sy: f64,
    /// Source pixels per user-space pixel.
    kx: f64,
    ky: f64,
}

impl Mapping {
    /// The source point (in pixels, the center of pixel `i` at `i + 0.5`)
    /// that the device point `(x, y)` shows.
    #[inline]
    fn source_at(&self, x: f64, y: f64) -> (f64, f64) {
        let (u, v) = self.inverse.apply(x, y);
        (
            self.sx + (u - self.dx) * self.kx,
            self.sy + (v - self.dy) * self.ky,
        )
    }

    /// The source pixels that one device pixel step along x and along y
    /// spans: the filter is an upscale if both are below 1.
    fn steps(&self) -> (f64, f64) {
        let along = |a: f64, b: f64| ((a * self.kx).powi(2) + (b * self.ky).powi(2)).sqrt();
        (
            along(self.inverse.a, self.inverse.b),
            along(self.inverse.c, self.inverse.d),
        )
    }
}

/// The part of a canvas that a draw changes and how it reads its source.
struct Plan {
    shape: Shape,
    mapping: Mapping,
    filter: Filter,
}

/// The shape of the destination rectangle `r` under `m`: whole pixels for a
/// transform that keeps rectangles axis-aligned, the coverage of the area
/// otherwise.
fn shape_of(r: &Rects, m: &Matrix, size: (u32, u32)) -> Shape {
    if !m.keeps_axes() {
        return coverage::rect_shape((r.dx, r.dy, r.dw, r.dh), m, size, true);
    }
    let (x0, y0) = m.apply(r.dx, r.dy);
    let (x1, y1) = m.apply(r.dx + r.dw, r.dy + r.dh);
    if [x0, y0, x1, y1].iter().any(|v| v.is_nan()) {
        return Shape::Empty;
    }
    let (lo_x, hi_x) = (x0.min(x1), x0.max(x1));
    let (lo_y, hi_y) = (y0.min(y1), y0.max(y1));
    // Rounded to whole pixels; along an axis where the rectangle is smaller
    // than a pixel, anti-aliased (measured at 0.5 x 0.5).
    let axis = |lo: f64, hi: f64, n: u32| {
        if hi - lo < 1.0 {
            Axis::new(lo, hi, n)
        } else {
            Axis::rounded(lo, hi, n)
        }
    };
    match axis(lo_x, hi_x, size.0).zip(axis(lo_y, hi_y, size.1)) {
        Some((x, y)) => Shape::Rect { x, y },
        None => Shape::Empty,
    }
}

impl Canvas {
    /// `drawImage(image, ...)`: the source rectangle `src` (x, y, width,
    /// height, in pixels of the image) drawn into the rectangle `dst` (user
    /// space), under the transform, with the smoothing, global alpha and
    /// composite operation of the state. The caller gives the rectangles of
    /// the call's form (3, 5 or 9 arguments). Does nothing for a rectangle
    /// that is empty or not finite or a source outside the image (no error,
    /// as in Chromium). An image that is not origin-clean taints the canvas
    /// when the rectangles are valid.
    ///
    /// The source may be this canvas's own pixels (a snapshot taken before
    /// the call, `data` of [`Canvas::snapshot`]): the draw reads the old
    /// content and the copy that this makes is counted as work.
    pub fn draw_image(&mut self, image: &ImageSource<'_>, src: [f64; 4], dst: [f64; 4]) {
        if self.has_effects() {
            let extent = normalize((image.width, image.height), src, dst)
                .and_then(|r| self.rect_extent(r.dx, r.dy, r.dw, r.dh));
            self.with_effects(extent, false, &mut |c| c.draw_image(image, src, dst));
            return;
        }
        let expected = u64::from(image.width) * u64::from(image.height) * 4;
        if image.data.len() as u64 != expected {
            return;
        }
        let Some(rects) = normalize((image.width, image.height), src, dst) else {
            return;
        };
        // Taints only a draw that has a rectangle to draw (Chromium,
        // measured: an empty source rectangle or one outside the image
        // does not).
        if !image.origin_clean {
            self.origin_clean = false;
        }
        let m = self.state.transform;
        if m.is_singular() || self.bitmap.is_none() || self.budget.exhausted() {
            return;
        }
        let Some(inverse) = m.inverse() else {
            return;
        };
        let size = (self.width, self.height);
        let shape = shape_of(&rects, &m, size);
        let (kx, ky) = (rects.sw / rects.dw, rects.sh / rects.dh);
        let mut mapping = Mapping {
            inverse,
            dx: rects.dx,
            dy: rects.dy,
            sx: rects.sx,
            sy: rects.sy,
            kx,
            ky,
        };
        let filter = self.filter_for(&mapping);
        let unscaled =
            m.a == 1.0 && m.d == 1.0 && m.b == 0.0 && m.c == 0.0 && kx == 1.0 && ky == 1.0;
        if unscaled && filter != Filter::Nearest {
            snap_mapping(&mut mapping, &m);
        }
        // Reading the own bitmap: the next write copies it (it is shared
        // with the snapshot of the caller).
        let own = self
            .bitmap
            .as_ref()
            .is_some_and(|b| std::ptr::eq(b.data().as_ptr(), image.data.as_ptr()));
        if own
            && !self
                .budget
                .spend_work(u64::from(self.width) * u64::from(self.height))
        {
            return;
        }
        let plan = Plan {
            shape,
            mapping,
            filter,
        };
        if unscaled && self.copy_rows(image, &plan, &rects, &m) {
            return;
        }
        self.sample(image, &plan);
    }

    /// The filter of the state for a draw: nearest without smoothing; the
    /// quality's filter when the image is scaled up along both axes.
    fn filter_for(&self, mapping: &Mapping) -> Filter {
        if !self.state.smoothing {
            return Filter::Nearest;
        }
        let (stx, sty) = mapping.steps();
        let up = stx < 1.0 - 1e-9 && sty < 1.0 - 1e-9;
        match self.state.smoothing_quality {
            Quality::Medium if up => Filter::Medium,
            Quality::High if up => Filter::High,
            _ => Filter::Low,
        }
    }

    /// The general path: every pixel of the plan's shape samples the source
    /// and composites.
    fn sample(&mut self, image: &ImageSource<'_>, plan: &Plan) {
        let op = self.state.composite;
        let float = op.uses_float();
        let (scale, mask) = alpha_plan(op, self.state.global_alpha);
        let reader = Reader::new(image);
        let mapping = plan.mapping;
        // A draw that costs more than the rest of the task's budget takes
        // a cheaper filter, or is skipped: no call costs more than the
        // budget allows (the limit is crossed by at most the cost of a
        // draw that fits).
        let Some(filter) = self.affordable_filter(&plan.shape, op, plan.filter) else {
            return;
        };
        let weight = filter.weight();
        if op == Composite::SourceOver
            && matches!(filter, Filter::Nearest | Filter::Low)
            && !general_only()
            && self.sample_rows(image, plan, filter, mask)
        {
            return;
        }
        self.draw(&plan.shape, op, weight, mask, |x, y| {
            let (sx, sy) = mapping.source_at(f64::from(x) + 0.5, f64::from(y) + 0.5);
            Source::from_premul(reader.sample(filter, sx, sy), scale, float)
        });
    }

    /// The fast path of [`Canvas::sample`] for `source-over` with the nearest
    /// or the `low` filter, under a transform without rotation or shear (the
    /// sprites and the scaled layers of a game), with no clip or a clip of
    /// whole pixels: the source column of each pixel and the source row of
    /// each line come from tables computed once for the draw, not from the
    /// matrix for each pixel. The arithmetic of each coordinate is that of
    /// [`Mapping::source_at`] with the terms that are zero left out, and the
    /// blend is [`composite::source_over`], so the bytes equal the general
    /// path's (the test `the_fast_path_equals_the_general_path`). Returns
    /// false, having done nothing, for a draw of another form; true when it
    /// drew (or was refused by the work budget).
    fn sample_rows(
        &mut self,
        image: &ImageSource<'_>,
        plan: &Plan,
        filter: Filter,
        mask: u8,
    ) -> bool {
        let (shape, mapping) = (&plan.shape, &plan.mapping);
        let inv = &mapping.inverse;
        let Shape::Rect { x: ax, y: ay } = shape else {
            return false;
        };
        if inv.b != 0.0 || inv.c != 0.0 {
            return false;
        }
        if self.state.clip.as_ref().is_some_and(|c| !c.0.is_whole()) {
            return false;
        }
        let (sx0, sy0, sx1, sy1) = shape.bounds();
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let (x0, y0, x1, y1) = (sx0.max(cx0), sy0.max(cy0), sx1.min(cx1), sy1.min(cy1));
        let cost = self.draw_cost(shape, Composite::SourceOver, filter.weight());
        if cost == 0 || !self.budget.spend_work(cost) {
            return true;
        }
        let width = self.width as usize;
        let Some(data) = self.pixels_mut() else {
            return true;
        };
        let (dest, _) = data.as_chunks_mut::<4>();
        let (source, _) = image.data.as_chunks::<4>();
        let image_w = image.width as usize;
        let (iw, ih) = (i64::from(image.width), i64::from(image.height));
        let cols: Vec<Tap> = (x0..x1)
            .map(|x| {
                let u = inv.a * (f64::from(x) + 0.5) + inv.e;
                Tap::new(filter, mapping.sx + (u - mapping.dx) * mapping.kx, iw)
            })
            .collect();
        let covers: Vec<u8> = (x0..x1).map(|x| ax.at(x)).collect();
        for y in y0..y1 {
            let v = inv.d * (f64::from(y) + 0.5) + inv.f;
            let tap = Tap::new(filter, mapping.sy + (v - mapping.dy) * mapping.ky, ih);
            let (Some(top), Some(bottom)) = (
                source.get(tap.lo * image_w..(tap.lo + 1) * image_w),
                source.get(tap.hi * image_w..(tap.hi + 1) * image_w),
            ) else {
                continue;
            };
            let base = y as usize * width;
            let Some(out) = dest.get_mut(base + x0 as usize..base + x1 as usize) else {
                continue;
            };
            let row = SourceRow {
                top,
                bottom,
                wy: (16 - tap.w, tap.w),
                cover_y: u32::from(ay.at(y)),
            };
            draw_row(out, (&cols, &covers), &row, filter, mask);
        }
        self.note_change();
        true
    }

    /// `wanted`, or the next cheaper filter (`high` or `medium`, then `low`,
    /// then nearest) whose cost fits in what is left of the task's work
    /// budget; `None` if not even nearest fits.
    fn affordable_filter(&self, shape: &Shape, op: Composite, wanted: Filter) -> Option<Filter> {
        let left = self.budget.work_left();
        let chosen = [wanted, Filter::Low, Filter::Nearest]
            .into_iter()
            .find(|f| {
                f.weight() <= wanted.weight() && self.draw_cost(shape, op, f.weight()) <= left
            });
        if chosen != Some(wanted) {
            self.budget.note_degraded(chosen.is_none());
        }
        chosen
    }

    /// The path of the sprites: an unscaled draw at a whole offset copies
    /// the rows. Returns false if the draw is not of this form (the general
    /// path then draws it).
    fn copy_rows(
        &mut self,
        image: &ImageSource<'_>,
        plan: &Plan,
        rects: &Rects,
        m: &Matrix,
    ) -> bool {
        // A clip needs the coverage of the general path.
        if self.state.clip.is_some() {
            return false;
        }
        let Shape::Rect { x, y } = &plan.shape else {
            return false;
        };
        if !(x.whole() && y.whole()) || rects.sx.fract() != 0.0 || rects.sy.fract() != 0.0 {
            return false;
        }
        // The source pixel of device pixel `p` is `p + k`.
        let Some(kx) = whole_offset(plan.filter, m.e, &plan.mapping, true) else {
            return false;
        };
        let Some(ky) = whole_offset(plan.filter, m.f, &plan.mapping, false) else {
            return false;
        };
        let op = self.state.composite;
        let (x0, y0, x1, y1) = plan.shape.bounds();
        // The work: the rows copied, the unbounded operations also clear
        // the bitmap.
        let inside = area(x0, y0, x1, y1);
        let cost = if op.unbounded() {
            u64::from(self.width) * u64::from(self.height)
        } else {
            inside
        };
        if cost == 0 || !self.budget.spend_work(cost) {
            return true;
        }
        let (width, height) = (self.width, self.height);
        let (scale, mask) = alpha_plan(op, self.state.global_alpha);
        let float = op.uses_float();
        let reader = Reader::new(image);
        let Some(data) = self.pixels_mut() else {
            return true;
        };
        if op.unbounded() {
            crate::clear_outside(data, (width, height), (x0, y0, x1, y1));
        }
        for dy in y0..y1 {
            for dx in x0..x1 {
                let (sx, sy) = (i64::from(dx) + kx, i64::from(dy) + ky);
                let p = reader.pixel(sx, sy);
                let Some(d) = get(data, width, dx, dy) else {
                    continue;
                };
                let out = if op == Composite::SourceOver && mask == 255 {
                    match p[3] {
                        255 => p,
                        0 => continue,
                        _ => composite::source_over(p, d, 255),
                    }
                } else {
                    composite::blend(op, &Source::from_premul(p, scale, float), d, mask)
                };
                put(data, width, dx, dy, out);
            }
        }
        self.note_change();
        true
    }
}

/// The whole offset `k` with source pixel = device pixel + `k` along an
/// axis for an unscaled draw, or `None` if the offset is not whole (the
/// general path samples it). `translation` is the matrix's `e` or `f`.
fn whole_offset(filter: Filter, translation: f64, mapping: &Mapping, x_axis: bool) -> Option<i64> {
    let (d, s) = if x_axis {
        (mapping.dx, mapping.sx)
    } else {
        (mapping.dy, mapping.sy)
    };
    // The source coordinate of the center of device pixel `p` is
    // `p + 0.5 - (d + translation) + s`.
    let shift = s - (d + translation);
    if filter == Filter::Nearest {
        // The nearest pixel: `floor(p + 0.5 + shift - NUDGE)`.
        return Some((shift + 0.5 - NUDGE).floor() as i64);
    }
    // A bilinear sample is a copy where the offset is whole.
    let k = shift.round();
    ((shift - k).abs() < WHOLE && k.abs() < 1e15).then_some(k as i64)
}

/// Snaps the destination origin of an unscaled draw so that an offset within
/// [`SNAP`] of a whole number is whole.
fn snap_mapping(mapping: &mut Mapping, m: &Matrix) {
    let adjust = |d: &mut f64, s: f64, t: f64| {
        let shift = s - (*d + t);
        let k = shift.round();
        if (shift - k).abs() < SNAP {
            *d = s - t - k;
        }
    };
    adjust(&mut mapping.dx, mapping.sx, m.e);
    adjust(&mut mapping.dy, mapping.sy, m.f);
}

#[cfg(test)]
thread_local! {
    /// Set by a test to make every draw take the general path (the fast path's reference).
    pub(crate) static GENERAL_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True when a test asks for the general path.
fn general_only() -> bool {
    #[cfg(test)]
    {
        GENERAL_ONLY.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// The source rows of one line of the fast path ([`Canvas::sample_rows`]).
struct SourceRow<'a> {
    /// The pixels of the source row at the tap's `lo`, and at its `hi`.
    top: &'a [[u8; 4]],
    bottom: &'a [[u8; 4]],
    /// The weights of `top` and `bottom` out of 16.
    wy: (u32, u32),
    /// The coverage of the destination rectangle on this line.
    cover_y: u32,
}

/// Draws one line of the fast path: `out` are the destination pixels, `cols`
/// the source taps and `covers` the horizontal coverage of each. The blend is
/// [`composite::source_over`].
fn draw_row(
    out: &mut [[u8; 4]],
    (cols, covers): (&[Tap], &[u8]),
    row: &SourceRow<'_>,
    filter: Filter,
    mask: u8,
) {
    for ((d, col), &cover_x) in out.iter_mut().zip(cols).zip(covers) {
        // The coverage of the rectangle at the pixel, then the global
        // alpha's mask.
        let cover = if cover_x == 255 {
            row.cover_y as u8
        } else {
            (u32::from(cover_x) * row.cover_y / 255) as u8
        };
        let c = scaled(cover, mask);
        if c == 0 {
            continue;
        }
        let p = if filter == Filter::Nearest {
            row.top.get(col.lo).copied().unwrap_or([0; 4])
        } else {
            let (Some(&a), Some(&b), Some(&e), Some(&f)) = (
                row.top.get(col.lo),
                row.top.get(col.hi),
                row.bottom.get(col.lo),
                row.bottom.get(col.hi),
            ) else {
                continue;
            };
            blend_taps([a, b, e, f], (16 - col.w, col.w), row.wy)
        };
        if p == [0; 4] {
            continue;
        }
        *d = if c == 255 && p[3] == 255 {
            p
        } else {
            composite::source_over(p, *d, c)
        };
    }
}

/// The `low` filter's blend of four taps `[a, b, e, f]` (top left, top right,
/// bottom left, bottom right) with the 4-bit weights `wx` (left, right) and
/// `wy` (top, bottom): the sum shifted (see the module comment). Shared by
/// [`Reader::sample`] and the fast path, so that their bytes are equal.
fn blend_taps(taps: [[u8; 4]; 4], wx: (u32, u32), wy: (u32, u32)) -> [u8; 4] {
    let weights = [wx.0 * wy.0, wx.1 * wy.0, wx.0 * wy.1, wx.1 * wy.1];
    let mut out = [0u8; 4];
    for (i, o) in out.iter_mut().enumerate() {
        let sum: u32 = taps
            .iter()
            .zip(weights)
            .map(|(p, w)| u32::from(p[i]) * w)
            .sum();
        *o = (sum >> 8).min(255) as u8;
    }
    out
}

/// The source taps of one column or one line of a draw: the pixels `lo` and
/// `hi` (clamped to the image, in pixels) and the weight `w` of `hi` out of
/// 16 (the `low` filter).
#[derive(Clone, Copy)]
struct Tap {
    lo: usize,
    hi: usize,
    w: u32,
}

impl Tap {
    /// The taps for the source coordinate `s` (the center of pixel `i` at `i + 0.5`) along
    /// an axis of `size` pixels: as [`Reader::sample`] chooses them.
    fn new(filter: Filter, s: f64, size: i64) -> Tap {
        let clamp = |i: i64| i.clamp(0, (size - 1).max(0)) as usize;
        if filter == Filter::Nearest {
            let i = clamp((s - NUDGE).floor() as i64);
            return Tap { lo: i, hi: i, w: 0 };
        }
        let (i, f) = split(s - 0.5);
        Tap {
            lo: clamp(i),
            hi: clamp(i.saturating_add(1)),
            w: (f * 16.0).floor() as u32,
        }
    }
}

/// Reads the pixels of an image source with clamped coordinates.
struct Reader<'a> {
    data: &'a [u8],
    width: i64,
    height: i64,
}

impl<'a> Reader<'a> {
    fn new(image: &ImageSource<'a>) -> Reader<'a> {
        Reader {
            data: image.data,
            width: i64::from(image.width),
            height: i64::from(image.height),
        }
    }

    /// The pixel at `(x, y)`; coordinates outside the image take the
    /// nearest edge pixel.
    #[inline]
    fn pixel(&self, x: i64, y: i64) -> [u8; 4] {
        let x = x.clamp(0, self.width - 1);
        let y = y.clamp(0, self.height - 1);
        let i = (y as usize * self.width as usize + x as usize) * 4;
        match self.data.get(i..i + 4) {
            Some(p) => [p[0], p[1], p[2], p[3]],
            None => [0; 4],
        }
    }

    /// The sample at the source point `(sx, sy)`.
    fn sample(&self, filter: Filter, sx: f64, sy: f64) -> [u8; 4] {
        match filter {
            Filter::Nearest => self.pixel((sx - NUDGE).floor() as i64, (sy - NUDGE).floor() as i64),
            Filter::Low => self.bilinear(sx, sy),
            Filter::Medium => self.bilinear_exact(sx, sy),
            Filter::High => self.bicubic(sx, sy),
        }
    }

    /// `low`: 4-bit weights, the sum shifted (see the module comment).
    fn bilinear(&self, sx: f64, sy: f64) -> [u8; 4] {
        let ((ix, fx), (iy, fy)) = (split(sx - 0.5), split(sy - 0.5));
        let wx = (fx * 16.0).floor() as u32;
        let wy = (fy * 16.0).floor() as u32;
        let taps = [
            self.pixel(ix, iy),
            self.pixel(ix + 1, iy),
            self.pixel(ix, iy + 1),
            self.pixel(ix + 1, iy + 1),
        ];
        blend_taps(taps, (16 - wx, wx), (16 - wy, wy))
    }

    /// `medium`: exact weights in `f32` on the values over 255, the two
    /// rows first, rounded to even (fitted to the bytes of the probe: all but
    /// 5 of 370 pixels, each one level off).
    fn bilinear_exact(&self, sx: f64, sy: f64) -> [u8; 4] {
        let ((ix, fx), (iy, fy)) = (split(sx - 0.5), split(sy - 0.5));
        let (fx, fy) = (fx as f32, fy as f32);
        let unit = |p: [u8; 4]| p.map(|c| f32::from(c) * (1.0 / 255.0));
        let (a, b) = (unit(self.pixel(ix, iy)), unit(self.pixel(ix + 1, iy)));
        let (c, d) = (
            unit(self.pixel(ix, iy + 1)),
            unit(self.pixel(ix + 1, iy + 1)),
        );
        let mut out = [0u8; 4];
        for (i, o) in out.iter_mut().enumerate() {
            let top = a[i] * (1.0 - fx) + b[i] * fx;
            let bottom = c[i] * (1.0 - fx) + d[i] * fx;
            let v = (top * (1.0 - fy) + bottom * fy) * 255.0;
            *o = v.round_ties_even().clamp(0.0, 255.0) as u8;
        }
        out
    }

    /// `high`: the bicubic filter of Mitchell and Netravali (B = C = 1/3)
    /// over 4 x 4 taps on premultiplied values; the colors are clamped to the
    /// alpha.
    fn bicubic(&self, sx: f64, sy: f64) -> [u8; 4] {
        let ((ix, fx), (iy, fy)) = (split(sx - 0.5), split(sy - 0.5));
        let (wx, wy) = (mitchell(fx), mitchell(fy));
        let mut acc = [0.0f64; 4];
        for (j, wj) in wy.iter().enumerate() {
            for (i, wi) in wx.iter().enumerate() {
                let p = self.pixel(ix - 1 + i as i64, iy - 1 + j as i64);
                let w = wi * wj;
                for (a, c) in acc.iter_mut().zip(p) {
                    *a += f64::from(c) * w;
                }
            }
        }
        let alpha = (acc[3] + 0.5).floor().clamp(0.0, 255.0);
        let color = |v: f64| (v + 0.5).floor().clamp(0.0, alpha) as u8;
        [color(acc[0]), color(acc[1]), color(acc[2]), alpha as u8]
    }
}

/// The whole part and the fraction of a tap coordinate; a fraction within
/// [`WHOLE`] of 1 is the next whole number (floating-point error).
fn split(x: f64) -> (i64, f64) {
    let whole = x.floor();
    let fraction = x - whole;
    if fraction > 1.0 - WHOLE {
        (whole as i64 + 1, 0.0)
    } else {
        (whole as i64, fraction)
    }
}

/// The weights of the four taps at `-1, 0, 1, 2` around the sample for the
/// fraction `t` of the Mitchell-Netravali filter (B = C = 1/3).
fn mitchell(t: f64) -> [f64; 4] {
    const B: f64 = 1.0 / 3.0;
    const C: f64 = 1.0 / 3.0;
    let k = |x: f64| {
        let x = x.abs();
        if x < 1.0 {
            ((12.0 - 9.0 * B - 6.0 * C) * x.powi(3)
                + (-18.0 + 12.0 * B + 6.0 * C) * x.powi(2)
                + (6.0 - 2.0 * B))
                / 6.0
        } else if x < 2.0 {
            ((-B - 6.0 * C) * x.powi(3)
                + (6.0 * B + 30.0 * C) * x.powi(2)
                + (-12.0 * B - 48.0 * C) * x
                + (8.0 * B + 24.0 * C))
                / 6.0
        } else {
            0.0
        }
    };
    [k(t + 1.0), k(t), k(1.0 - t), k(2.0 - t)]
}

#[cfg(test)]
mod tests;
