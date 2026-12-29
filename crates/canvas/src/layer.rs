//! Shadows and filters of the 2D context (HTML "drawing model",
//! <https://html.spec.whatwg.org/multipage/canvas.html#drawing-model>; ADR
//! 0071 section 5): a draw with a shadow or a filter renders its shape on a layer,
//! filters the layer, composites the blurred, tinted shadow of the layer and
//! then the layer itself with the composite operation and the clip.
//!
//! The shadow of a shape uses the transform only through the shape: the
//! offsets and the blur are canvas pixels. The blur is a Gaussian with a
//! standard deviation of half of `shadowBlur`, capped at [`MAX_SIGMA`]: the
//! three box blurs of the CSS `blur()` approximation from a deviation of
//! [`GAUSSIAN_BELOW`], below it the kernel itself (measured in Chromium 148:
//! the edge of a wide shape follows the Gaussian within 3 levels from
//! `shadowBlur` 2; the boxes of a deviation below 1.6 are one pixel wide and
//! blur nothing, and at `shadowBlur` 4 their tails are 4 levels short).
//!
//! The layer of the shadow is rendered apart from the layer of the shape, so
//! that a shape outside the canvas that shadows into it is drawn. A layer
//! holds only the window of the shape's bounds (with the reach of the blur or
//! filter) that can reach the canvas inside the clip: a draw costs what its
//! shape covers, not the canvas.

use std::fmt;
use std::rc::Rc;

use crate::coverage::{Axis, Shape};
use crate::matrix::Matrix;
use crate::{Canvas, Composite, DrawState, Source, color, size_allowed};

/// The largest standard deviation of a blur, in canvas pixels.
pub const MAX_SIGMA: f32 = 256.0;

/// The most work of one layer pixel in units of a solid fill's pixel: the
/// clear, the scan and the composite.
const LAYER_WORK: u64 = 2;

/// The work of blurring one pixel with the boxes.
const BLUR_WORK: u64 = 6;

/// The work of blurring one pixel with the kernel, per offset of the kernel:
/// one multiply-add in each of the two passes.
const GAUSSIAN_TAP_WORK: u64 = 1;

/// The deviation below which the blur is the Gaussian kernel itself.
const GAUSSIAN_BELOW: f32 = 8.0;

/// The weights of the kernel add up to this.
const WEIGHT_ONE: u32 = 1 << 16;

/// The work of copying one point of the path to a layer.
const POINT_WORK: u64 = 8;

/// The filter of `ctx.filter`, applied to a layer. The engine gives the
/// implementation (the pixel work of CSS `filter`).
pub trait LayerFilter: fmt::Debug {
    /// The pixels beyond its content that the filter reads or writes.
    fn reach(&self) -> u32;
    /// The work of the filter for a layer of `pixels` pixels.
    fn work(&self, pixels: u64) -> u64;
    /// Applies the filter to `width` by `height` premultiplied RGBA pixels;
    /// `scratch` has the same length as `data`.
    fn apply(&self, data: &mut [u8], scratch: &mut [u8], width: usize, height: usize);
}

/// `ctx.filter`: the string that the getter returns and the filter, `None`
/// for `none`.
#[derive(Clone, Debug)]
pub struct FilterState {
    /// The string.
    pub text: Rc<str>,
    /// The filter.
    pub filter: Option<Rc<dyn LayerFilter>>,
}

impl Default for FilterState {
    fn default() -> FilterState {
        FilterState {
            text: Rc::from("none"),
            filter: None,
        }
    }
}

impl PartialEq for FilterState {
    fn eq(&self, other: &FilterState) -> bool {
        self.text == other.text
    }
}

/// `shadowColor`, `shadowBlur`, `shadowOffsetX` and `shadowOffsetY`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shadow {
    /// Straight RGBA.
    pub color: [u8; 4],
    /// The serialization of a color with its own form.
    pub text: Option<Rc<str>>,
    /// `shadowBlur`, at least 0.
    pub blur: f64,
    /// `shadowOffsetX`.
    pub dx: f64,
    /// `shadowOffsetY`.
    pub dy: f64,
}

impl Shadow {
    /// True if a draw has a shadow (HTML: the color is not transparent and
    /// one of the blur and the offsets is not 0).
    pub fn visible(&self) -> bool {
        self.color[3] != 0 && (self.blur != 0.0 || self.dx != 0.0 || self.dy != 0.0)
    }

    /// The standard deviation of the blur in pixels.
    fn sigma(&self) -> f32 {
        ((self.blur / 2.0) as f32).min(MAX_SIGMA)
    }
}

/// The size of one box of the three box blurs of a standard deviation.
fn box_size(sigma: f32) -> usize {
    let d = (sigma * 3.0 * (2.0 * std::f32::consts::PI).sqrt() / 4.0 + 0.5).floor();
    d as usize
}

/// The distance in pixels to which the kernel of a deviation reaches: three
/// deviations, at least one pixel.
fn kernel_radius(sigma: f32) -> usize {
    (sigma * 3.0).ceil().max(1.0) as usize
}

/// How far the blur reaches.
fn blur_reach(sigma: f32) -> u32 {
    if sigma <= 0.0 {
        return 0;
    }
    if sigma < GAUSSIAN_BELOW {
        return u32::try_from(kernel_radius(sigma)).unwrap_or(u32::MAX);
    }
    let d = box_size(sigma);
    if d < 2 {
        0
    } else {
        u32::try_from(3 * d / 2 + 1).unwrap_or(u32::MAX)
    }
}

/// The boxes (pixels before and after) of the three passes for a box of `d`
/// (Filter Effects 1, the approximation of a Gaussian blur).
fn passes(d: usize) -> [(usize, usize); 3] {
    let half = d / 2;
    if d.is_multiple_of(2) {
        [(half, half - 1), (half - 1, half), (half, half)]
    } else {
        [(half, half); 3]
    }
}

/// One box blur of a line of `len` values that starts at `start` with
/// `step` between them: the mean of the values `before` to `after` each one,
/// zero outside the line.
fn box_line(
    data: &[u8],
    out: &mut [u8],
    (start, step, len): (usize, usize, usize),
    (before, after): (usize, usize),
) {
    let size = (before + after + 1) as u32;
    let at = |i: usize| u32::from(data.get(start + i * step).copied().unwrap_or(0));
    let mut sum: u32 = (0..after.min(len)).map(at).sum();
    for i in 0..len {
        if i + after < len {
            sum += at(i + after);
        }
        if i > before {
            sum -= at(i - before - 1);
        }
        if let Some(o) = out.get_mut(start + i * step) {
            *o = u8::try_from((sum + size / 2) / size).unwrap_or(u8::MAX);
        }
    }
}

/// The error function (Abramowitz and Stegun 7.1.26, an error below 2e-7).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736
                + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    (1.0 - poly * (-x * x).exp()).copysign(x)
}

/// The weights of the Gaussian kernel of `sigma` for the offsets `-r` to
/// `r`, as the integral of the density over each pixel, in units of
/// `1 / WEIGHT_ONE`; the rounding goes to the center.
fn gaussian_kernel(sigma: f32) -> Vec<u32> {
    let r = kernel_radius(sigma);
    let s = f64::from(sigma) * std::f64::consts::SQRT_2;
    let cdf = |x: f64| f64::midpoint(1.0, erf(x / s));
    let raw: Vec<f64> = (0..=2 * r)
        .map(|i| {
            let x = i as f64 - r as f64;
            cdf(x + 0.5) - cdf(x - 0.5)
        })
        .collect();
    let total: f64 = raw.iter().sum();
    let mut weights: Vec<u32> = raw
        .iter()
        .map(|w| (w / total * f64::from(WEIGHT_ONE)).round() as u32)
        .collect();
    let sum: u32 = weights.iter().sum();
    if let Some(center) = weights.get_mut(r) {
        *center = (*center + WEIGHT_ONE).saturating_sub(sum);
    }
    weights
}

/// The Gaussian blur of a plane of alphas: a pass along the rows into 16 bits
/// (alpha times 256), then along the columns.
fn gaussian_alpha(data: &mut [u8], width: usize, height: usize, sigma: f32) {
    let kernel = gaussian_kernel(sigma);
    let r = kernel.len() / 2;
    let mut rows = vec![0u16; data.len()];
    for (src, out) in data.chunks_exact(width).zip(rows.chunks_exact_mut(width)) {
        for (x, o) in out.iter_mut().enumerate() {
            let mut sum = 0u32;
            for (k, &w) in kernel.iter().enumerate() {
                if let Some(&a) = (x + k).checked_sub(r).and_then(|i| src.get(i)) {
                    sum += w * u32::from(a);
                }
            }
            *o = u16::try_from((sum + (WEIGHT_ONE >> 9)) >> 8).unwrap_or(u16::MAX);
        }
    }
    for x in 0..width {
        for y in 0..height {
            let mut sum = 0u64;
            for (k, &w) in kernel.iter().enumerate() {
                if let Some(&a) = (y + k)
                    .checked_sub(r)
                    .filter(|&j| j < height)
                    .and_then(|j| rows.get(j * width + x))
                {
                    sum += u64::from(w) * u64::from(a);
                }
            }
            let level = (sum + (u64::from(WEIGHT_ONE) << 7)) >> 24;
            if let Some(o) = data.get_mut(y * width + x) {
                *o = u8::try_from(level).unwrap_or(u8::MAX);
            }
        }
    }
}

/// Blurs a `width` by `height` plane of alphas with the standard deviation
/// `sigma`.
fn blur_alpha(data: &mut Vec<u8>, width: usize, height: usize, sigma: f32) {
    if sigma <= 0.0 || width == 0 {
        return;
    }
    if sigma < GAUSSIAN_BELOW {
        gaussian_alpha(data, width, height, sigma);
        return;
    }
    let d = box_size(sigma);
    if d < 2 {
        return;
    }
    let mut scratch = vec![0u8; data.len()];
    for pass in passes(d) {
        for y in 0..height {
            box_line(data, &mut scratch, (y * width, 1, width), pass);
        }
        std::mem::swap(data, &mut scratch);
    }
    for pass in passes(d) {
        for x in 0..width {
            box_line(data, &mut scratch, (x, width, height), pass);
        }
        std::mem::swap(data, &mut scratch);
    }
}

/// The bounds `(x0, y0, x1, y1)` (exclusive ends) of the pixels with a
/// nonzero alpha.
fn content_bounds(data: &[u8], width: usize) -> Option<(usize, usize, usize, usize)> {
    let mut bounds: Option<(usize, usize, usize, usize)> = None;
    if width == 0 {
        return None;
    }
    for (y, row) in data.chunks_exact(width * 4).enumerate() {
        let (pixels, _) = row.as_chunks::<4>();
        let Some(first) = pixels.iter().position(|p| p[3] != 0) else {
            continue;
        };
        let last = pixels.iter().rposition(|p| p[3] != 0).unwrap_or(first);
        bounds = Some(match bounds {
            None => (first, y, last + 1, y + 1),
            Some((x0, y0, x1, _)) => (x0.min(first), y0, x1.max(last + 1), y + 1),
        });
    }
    bounds
}

/// The bounds of a shape in device pixels: `[x0, y0, x1, y1]`.
pub(crate) type Extent = [f64; 4];

/// The pixels around a shape that its anti-aliasing, the snapping of glyphs
/// and the finer curves of a stroke can reach.
const SLACK: f64 = 3.0;

/// The bounds of the points, `None` without a point.
pub(crate) fn extent_of(points: impl IntoIterator<Item = (f64, f64)>) -> Option<Extent> {
    points.into_iter().fold(None, |all, (x, y)| {
        let [x0, y0, x1, y1] = all.unwrap_or([x, y, x, y]);
        Some([x0.min(x), y0.min(y), x1.max(x), y1.max(y)])
    })
}

/// `extent` grown by `by` on every side. A `by` that is not a number gives an
/// extent without bounds (the canvas's window then limits it).
pub(crate) fn grown([x0, y0, x1, y1]: Extent, by: f64) -> Extent {
    let by = if by.is_nan() { f64::INFINITY } else { by };
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

/// The part of the canvas plane that a layer holds: its first pixel and its
/// size. A layer pixel `(u, v)` is the canvas pixel `(u + x, v + y)`.
#[derive(Clone, Copy, Debug)]
struct Window {
    x: i64,
    y: i64,
    width: u32,
    height: u32,
}

impl Window {
    /// The pixels that hold the shape of `extent` moved by `offset` and that
    /// can reach a pixel of `visible` (the canvas inside the clip) through
    /// `reach` pixels of blur or filter. One pixel that the shape does not
    /// reach if there is no such pixel.
    fn new(
        extent: Option<Extent>,
        (dx, dy): (f64, f64),
        reach: u32,
        (vx0, vy0, vx1, vy1): (u32, u32, u32, u32),
    ) -> Window {
        let reach = i64::from(reach);
        let (lo_x, lo_y) = (i64::from(vx0) - reach, i64::from(vy0) - reach);
        let (hi_x, hi_y) = (i64::from(vx1) + reach, i64::from(vy1) + reach);
        let empty = Window {
            x: lo_x,
            y: lo_y,
            width: 1,
            height: 1,
        };
        let Some(extent) = extent else {
            return empty;
        };
        let [x0, y0, x1, y1] = grown(extent, SLACK + reach as f64);
        // `max` and `min` take the window's side for a NaN.
        let low = |v: f64, lo: i64, hi: i64| v.floor().max(lo as f64).min(hi as f64) as i64;
        let high = |v: f64, lo: i64, hi: i64| v.ceil().min(hi as f64).max(lo as f64) as i64;
        let (x0, x1) = (low(x0 + dx, lo_x, hi_x), high(x1 + dx, lo_x, hi_x));
        let (y0, y1) = (low(y0 + dy, lo_y, hi_y), high(y1 + dy, lo_y, hi_y));
        if x1 <= x0 || y1 <= y0 {
            return empty;
        }
        Window {
            x: x0,
            y: y0,
            width: u32::try_from(x1 - x0).unwrap_or(u32::MAX),
            height: u32::try_from(y1 - y0).unwrap_or(u32::MAX),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Set by a test to make every layer hold the whole canvas and the
    /// reach around it (the reference for the windowed layers).
    pub(crate) static FULL_LAYERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True when a test asks for layers of the whole canvas.
fn full_layers() -> bool {
    #[cfg(test)]
    {
        FULL_LAYERS.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

impl Canvas {
    /// True if a draw goes through a layer.
    pub(crate) fn has_effects(&self) -> bool {
        self.state.shadow.visible() || self.state.filter.filter.is_some()
    }

    /// The window of a layer for a shape of `extent` moved by `offset`.
    fn window(&self, extent: Option<Extent>, offset: (f64, f64), reach: u32) -> Window {
        if full_layers() {
            let all = [0.0, 0.0, f64::from(self.width), f64::from(self.height)];
            return Window::new(
                Some(grown(all, 1e9)),
                (0.0, 0.0),
                reach,
                (0, 0, self.width, self.height),
            );
        }
        Window::new(extent, offset, reach, self.clip_bounds())
    }

    /// Runs `draw` (a drawing call) with the shadow and the filter of the
    /// state. `extent` holds all pixels that the draw can cover (`None`: it
    /// covers none); `uses_path` is true if it reads the current path.
    pub(crate) fn with_effects(
        &mut self,
        extent: Option<Extent>,
        uses_path: bool,
        draw: &mut dyn FnMut(&mut Canvas),
    ) {
        if self.bitmap.is_none() || self.budget.exhausted() {
            return;
        }
        let filter = self.state.filter.filter.clone();
        let margin = filter.as_ref().map_or(0, |f| f.reach());
        let shadow = self.state.shadow.clone();
        let window = self.window(extent, (0.0, 0.0), margin);
        let image = self.render_layer(draw, window, (0.0, 0.0), uses_path, filter.as_ref());
        if shadow.visible() {
            let sigma = shadow.sigma();
            let reach = blur_reach(sigma).saturating_add(margin);
            let offset = (shadow.dx, shadow.dy);
            let moved = self.window(extent, offset, reach);
            if let Some(layer) = self.render_layer(draw, moved, offset, uses_path, filter.as_ref())
            {
                self.composite_shadow(&layer, &shadow, sigma, moved);
            }
        }
        if let Some(layer) = image {
            self.composite_layer(&layer, window);
        }
    }

    /// Draws on a new canvas that holds `window`, the shape moved by
    /// `offset`, then applies the filter. `None` past the budgets.
    fn render_layer(
        &mut self,
        draw: &mut dyn FnMut(&mut Canvas),
        window: Window,
        (dx, dy): (f64, f64),
        uses_path: bool,
        filter: Option<&Rc<dyn LayerFilter>>,
    ) -> Option<Canvas> {
        let (width, height) = (window.width, window.height);
        if !size_allowed(width, height) {
            // No work for a layer that cannot be.
            return None;
        }
        let pixels = u64::from(width) * u64::from(height);
        let points = if uses_path { self.path.len() as u64 } else { 0 };
        let work = pixels
            .saturating_mul(LAYER_WORK)
            .saturating_add(points.saturating_mul(POINT_WORK));
        if !self.budget.spend_work(work) {
            return None;
        }
        let mut layer = Canvas::new(width, height, false, &self.budget);
        layer.bitmap.as_ref()?;
        let (shift_x, shift_y) = (dx - window.x as f64, dy - window.y as f64);
        let shift = Matrix::new(1.0, 0.0, 0.0, 1.0, shift_x, shift_y);
        layer.state = DrawState {
            composite: Composite::SourceOver,
            clip: None,
            shadow: Shadow::default(),
            filter: FilterState::default(),
            transform: shift.then_before(&self.state.transform),
            ..self.state.clone()
        };
        if uses_path {
            layer.path = self.path.translated(shift_x, shift_y);
        }
        draw(&mut layer);
        self.origin_clean &= layer.origin_clean;
        if let Some(filter) = filter {
            if !self.budget.spend_work(filter.work(pixels)) {
                return None;
            }
            let bytes = pixels * 4;
            if !self.budget.reserve_bytes(bytes) {
                self.budget
                    .note_skipped("a filter: the memory of the canvases is used up");
                return None;
            }
            let mut scratch = vec![0u8; usize::try_from(bytes).ok()?];
            if let Some(data) = layer.pixels_mut() {
                filter.apply(data, &mut scratch, width as usize, height as usize);
            }
            self.budget.release_bytes(bytes);
        }
        Some(layer)
    }

    /// The rectangle of the canvas that a composite of the content `bounds`
    /// (layer pixels of `window`) must visit: all of it for an operation that
    /// changes what the source does not cover.
    fn composite_shape(
        &self,
        bounds: Option<(usize, usize, usize, usize)>,
        window: Window,
    ) -> Shape {
        let (w, h) = (self.width, self.height);
        let (x0, y0, x1, y1) = if self.state.composite.unbounded() {
            (0, 0, i64::from(w), i64::from(h))
        } else {
            let Some((x0, y0, x1, y1)) = bounds else {
                return Shape::Empty;
            };
            let at = |v: usize, origin: i64| i64::try_from(v).unwrap_or(i64::MAX) + origin;
            (
                at(x0, window.x),
                at(y0, window.y),
                at(x1, window.x),
                at(y1, window.y),
            )
        };
        let side = |v: i64, max: u32| v.clamp(0, i64::from(max)) as f64;
        Axis::new(side(x0, w), side(x1, w), w)
            .zip(Axis::new(side(y0, h), side(y1, h), h))
            .map_or(Shape::Empty, |(x, y)| Shape::Rect { x, y })
    }

    /// Composites the layer of `window`.
    fn composite_layer(&mut self, layer: &Canvas, window: Window) {
        let Some(bitmap) = layer.snapshot() else {
            return;
        };
        let data = bitmap.data();
        let width = layer.width as usize;
        let shape = self.composite_shape(content_bounds(data, width), window);
        let op = self.state.composite;
        let float = op.uses_float();
        self.draw(&shape, op, 1, 255, |x, y| {
            let Some((u, v)) = in_window(window, x, y) else {
                return Source::TRANSPARENT;
            };
            let i = (v * width + u) * 4;
            let p = data
                .get(i..i + 4)
                .map_or([0; 4], |p| [p[0], p[1], p[2], p[3]]);
            Source::from_premul(p, 1.0, float)
        });
    }

    /// Composites the shadow of the layer of `window`: its alpha, blurred, in
    /// the shadow color.
    fn composite_shadow(&mut self, layer: &Canvas, shadow: &Shadow, sigma: f32, window: Window) {
        let Some(bitmap) = layer.snapshot() else {
            return;
        };
        let (width, height) = (layer.width as usize, layer.height as usize);
        let pixels = width as u64 * height as u64;
        let content = content_bounds(bitmap.data(), width);
        let grow = blur_reach(sigma) as usize;
        let bounds = content.map(|(x0, y0, x1, y1)| {
            (
                x0.saturating_sub(grow),
                y0.saturating_sub(grow),
                (x1 + grow).min(width),
                (y1 + grow).min(height),
            )
        });
        let (bx0, by0, bx1, by1) = bounds.unwrap_or((0, 0, 0, 0));
        let (bw, bh) = (bx1 - bx0, by1 - by0);
        let area = bw as u64 * bh as u64;
        let per_pixel = if sigma < GAUSSIAN_BELOW {
            (2 * kernel_radius(sigma) as u64 + 1).saturating_mul(GAUSSIAN_TAP_WORK)
        } else {
            BLUR_WORK
        };
        if !self.budget.spend_work(area.saturating_mul(per_pixel)) || area > pixels {
            return;
        }
        if !self.budget.reserve_bytes(area.saturating_mul(4)) {
            self.budget
                .note_skipped("a shadow: the memory of the canvases is used up");
            return;
        }
        let mut alpha = vec![0u8; bw * bh];
        for y in 0..bh {
            for x in 0..bw {
                let i = ((by0 + y) * width + bx0 + x) * 4 + 3;
                if let (Some(a), Some(&v)) = (alpha.get_mut(y * bw + x), bitmap.data().get(i)) {
                    *a = v;
                }
            }
        }
        blur_alpha(&mut alpha, bw, bh, sigma);
        let [r, g, b, a] = shadow.color;
        let shape = self.composite_shape(bounds, window);
        let op = self.state.composite;
        let float = op.uses_float();
        self.draw(&shape, op, 1, 255, |x, y| {
            let mask = match in_window(window, x, y) {
                Some((u, v)) if u >= bx0 && u < bx1 && v >= by0 && v < by1 => {
                    alpha.get((v - by0) * bw + u - bx0).copied().unwrap_or(0)
                }
                _ => 0,
            };
            let alpha = ((u32::from(mask) * u32::from(a) + 127) / 255) as u8;
            let premul = [
                color::premultiply(r, alpha),
                color::premultiply(g, alpha),
                color::premultiply(b, alpha),
                alpha,
            ];
            Source::from_premul(premul, 1.0, float)
        });
        self.budget.release_bytes(area.saturating_mul(4));
    }
}

/// The layer pixel of the canvas pixel `(x, y)`, `None` outside the window.
fn in_window(window: Window, x: u32, y: u32) -> Option<(usize, usize)> {
    let u = u32::try_from(i64::from(x) - window.x).ok()?;
    let v = u32::try_from(i64::from(y) - window.y).ok()?;
    (u < window.width && v < window.height).then_some((u as usize, v as usize))
}

#[cfg(test)]
mod tests;
