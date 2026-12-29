//! Canvas 2D without JavaScript (ADR 0051): the bitmap of a `<canvas>`
//! element and the state and drawing operations of its 2D context (HTML
//! "the 2D rendering context",
//! <https://html.spec.whatwg.org/multipage/canvas.html#2dcontext>).
//!
//! The web bindings (`swb-web`) convert the arguments of a script's calls
//! and call [`Canvas`]; the engine takes a snapshot of the bitmap
//! ([`Canvas::snapshot`]) for the display list when it changed. The bitmap is
//! premultiplied 8-bit RGBA in a `tiny_skia::Pixmap` behind an `Arc`, so a
//! snapshot costs nothing and the next draw copies the pixels only if a
//! frame still holds the old ones.
//!
//! - `composite`: the composite operations and the blend of a pixel.
//! - `color`: premultiplication with Chromium's rounding.
//! - `coverage`: the coverage of the pixels by a rectangle.
//! - `path`, `raster`: the current path and the coverage of a filled path.
//! - `paths`: the path methods of the context (`fill`, `clip`, `isPointInPath`).
//! - `stroke`, `hairline`, `strokes`: the line styles, the outline of a
//!   stroke, the strokes of device width up to one pixel, and `stroke()` and
//!   `strokeRect()` (ADR 0052).
//! - `clip`: the clipping region.
//! - `gradient`: `CanvasGradient`.
//! - `image`: `drawImage`, `getImageData` and `putImageData`; the row copy
//!   of an unscaled draw and the per-line samplers of a scaled one.
//! - `text`: `fillText` and `strokeText` with the page's fonts; `measure`:
//!   `measureText` (ADR 0071).
//! - `pattern`: `CanvasPattern`; `path2d`: `Path2D` and `roundRect` (ADR
//!   0071).
//! - `layer`: shadows and `filter` (ADR 0071).
//! - `png`: the PNG encoder of `toDataURL`.
//! - `frame`: a bitmap filled by a frame source (a WebGL context, ADR 0060).
//! - `matrix`: the transform.
//! - `document`: what the canvases of a document share: the memory and work
//!   budgets and the changed flag.
//!
//! Every number from a script is checked here too: non-finite values draw
//! nothing (also a transform product that overflows), sizes are clipped to
//! the bitmap, the work of a task is bounded, and nothing panics.

#![allow(
    clippy::many_single_char_names,
    reason = "the names of the standard: x, y, w, h, dx, dy"
)]

mod clip;
mod color;
mod composite;
mod coverage;
mod document;
mod frame;
mod gradient;
mod hairline;
mod image;
mod layer;
mod matrix;
mod measure;
mod path;
mod path2d;
mod paths;
mod pattern;
mod placeholder;
mod png;
mod raster;
mod stroke;
mod strokes;
mod text;

use std::rc::Rc;
use std::sync::Arc;

pub use color::premultiply;
pub use composite::Composite;
pub use document::{
    ByteCharge, DOCUMENT_BYTES, DocumentCanvasState, SharedCanvasBytes, TASK_PIXELS,
};
pub use frame::{FrameSource, pixmap_from_rgba, premultiply_frame};
pub use gradient::{Gradient, GradientRef, MAX_STOPS};
pub use image::ImageSource;
pub use layer::{FilterState, LayerFilter, MAX_SIGMA, Shadow};
pub use matrix::Matrix;
pub use measure::TextMetrics;
pub use path2d::{MAX_PATH_COMMANDS, Path2d, PathCommand, Radii, corner_radii};
pub use paths::NegativeRadius;
pub use pattern::{Pattern, PatternRef};
pub use placeholder::{FramesInTransit, PlaceholderFrames, PlaceholderSource};
pub use raster::FillRule;
pub use stroke::{LineCap, LineJoin, LineStyle};
pub use text::{
    Family, FontCaps, FontKerning, FontSpec, FontStretch, Length, LengthUnit, Slant, TextAlign,
    TextBaseline, TextDirection, TextRendering, TextState, TextStyle,
};
pub use tiny_skia::Pixmap;

use clip::ClipRef;
use composite::Source;
use coverage::Shape;

/// The work of one pixel of a pattern, in solid pixels.
const PATTERN_WEIGHT: u64 = 4;

/// True for a size that a bitmap can have: not empty, within [`MAX_SIDE`] and
/// [`MAX_PIXELS`].
fn size_allowed(width: u32, height: u32) -> bool {
    let pixels = u64::from(width) * u64::from(height);
    width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE && pixels <= MAX_PIXELS
}

/// [`size_allowed`] for the callers of other crates: true for a size that a bitmap can have.
pub fn bitmap_size_allowed(width: u32, height: u32) -> bool {
    size_allowed(width, height)
}

/// The largest side of a bitmap, in pixels (Chromium's limit).
pub const MAX_SIDE: u32 = 32_767;

/// The most pixels of one bitmap: 64 Mi (256 MiB). A canvas past this or
/// [`MAX_SIDE`], or past the document's budget ([`DocumentCanvasState`]), has no bitmap:
/// it draws nothing, reads back transparent black and paints transparent.
pub const MAX_PIXELS: u64 = 1 << 26;

/// The deepest save stack. Further `save()` calls are counted and change
/// nothing; their `restore()` calls pop nothing.
pub const MAX_SAVE_DEPTH: usize = 1 << 18;

/// `imageSmoothingQuality`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    /// `low` (the default).
    #[default]
    Low,
    /// `medium`.
    Medium,
    /// `high`.
    High,
}

impl Quality {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<Quality> {
        match name {
            "low" => Some(Quality::Low),
            "medium" => Some(Quality::Medium),
            "high" => Some(Quality::High),
            _ => None,
        }
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Medium => "medium",
            Quality::High => "high",
        }
    }
}

/// The fill style: a color, a gradient or a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FillStyle {
    /// Straight 8-bit sRGB RGBA; the color that a gradient replaced stays
    /// here and is not used.
    pub color: [u8; 4],
    /// The serialization of a color that keeps its own form (`color()`,
    /// `lab()`, `oklch()`, mixes); `None` for colors that serialize from
    /// [`FillStyle::color`].
    pub text: Option<Rc<str>>,
    /// The gradient, if `fillStyle` holds one.
    pub gradient: Option<GradientRef>,
    /// The pattern, if `fillStyle` holds one.
    pub pattern: Option<PatternRef>,
}

impl Eq for GradientRef {}

impl Default for FillStyle {
    fn default() -> FillStyle {
        FillStyle {
            color: [0, 0, 0, 255],
            text: None,
            gradient: None,
            pattern: None,
        }
    }
}

/// The drawing state that `save()` and `restore()` keep (HTML "the
/// drawing state"; the path is not part of it).
#[derive(Clone, Debug, PartialEq)]
pub struct DrawState {
    /// `fillStyle`.
    pub fill: FillStyle,
    /// `globalAlpha`, in 0..=1.
    pub global_alpha: f64,
    /// `globalCompositeOperation`.
    pub composite: Composite,
    /// `imageSmoothingEnabled`.
    pub smoothing: bool,
    /// `imageSmoothingQuality`.
    pub smoothing_quality: Quality,
    /// The current transformation matrix.
    pub transform: Matrix,
    /// The clipping region (`None`: the whole bitmap).
    clip: Option<ClipRef>,
    /// `font`, `textAlign`, `textBaseline` and `direction`.
    pub text: TextState,
    /// `strokeStyle`.
    pub stroke: FillStyle,
    /// `lineWidth`, `lineCap`, `lineJoin`, `miterLimit`, the dash list and
    /// `lineDashOffset` (ADR 0052).
    pub line: LineStyle,
    /// The `shadow*` attributes.
    pub shadow: Shadow,
    /// `filter`.
    pub filter: FilterState,
}

impl Default for DrawState {
    fn default() -> DrawState {
        DrawState {
            fill: FillStyle::default(),
            global_alpha: 1.0,
            composite: Composite::SourceOver,
            smoothing: true,
            smoothing_quality: Quality::Low,
            transform: Matrix::IDENTITY,
            clip: None,
            text: TextState::default(),
            stroke: FillStyle::default(),
            line: LineStyle::default(),
            shadow: Shadow::default(),
            filter: FilterState::default(),
        }
    }
}

/// The bitmap and the 2D context state of one canvas.
#[derive(Debug)]
pub struct Canvas {
    width: u32,
    height: u32,
    /// `{alpha: false}`: the bitmap is opaque (cleared to opaque black).
    opaque: bool,
    bitmap: Option<Arc<Pixmap>>,
    /// The bytes taken from the budget for the bitmap.
    bytes: u64,
    state: DrawState,
    /// The current path (not part of the saved state).
    path: path::Path,
    stack: Vec<DrawState>,
    /// The `save()` calls past [`MAX_SAVE_DEPTH`] that no `restore()` has
    /// matched yet.
    skipped_saves: u64,
    /// What the canvases of the document share (memory, work, changed flag).
    budget: DocumentCanvasState,
    /// The bitmap changed since the last [`Canvas::take_changed`].
    changed: bool,
    /// Something was drawn once ([`Canvas::drawn`]).
    drawn: bool,
    /// HTML's origin-clean flag: false once an image of another origin was
    /// drawn (`getImageData` then throws). A new size sets it again
    /// (Chromium, measured), `reset()` does not.
    origin_clean: bool,
    /// What fills the bitmap: the frames of a WebGL context (`frame.rs`).
    frame_source: Option<Rc<dyn FrameSource>>,
    /// The boxes of the glyphs that `measureText` measured.
    glyph_bounds: measure::BoundsCache,
}

impl Drop for Canvas {
    fn drop(&mut self) {
        self.budget.release_bytes(self.bytes);
    }
}

impl Canvas {
    /// A canvas of `width` by `height` (the element's attributes) with a
    /// transparent (or, `opaque`, black) bitmap from the memory of `budget`.
    pub fn new(width: u32, height: u32, opaque: bool, budget: &DocumentCanvasState) -> Canvas {
        let mut canvas = Canvas {
            width: 0,
            height: 0,
            opaque,
            bitmap: None,
            bytes: 0,
            state: DrawState::default(),
            path: path::Path::default(),
            stack: Vec::new(),
            skipped_saves: 0,
            budget: budget.clone(),
            changed: true,
            drawn: false,
            origin_clean: true,
            frame_source: None,
            glyph_bounds: measure::BoundsCache::default(),
        };
        canvas.set_size(width, height);
        canvas
    }

    /// Sets the size and resets the bitmap and the state (HTML: setting
    /// `width` or `height`, also to the old value, and `reset()`).
    pub fn set_size(&mut self, width: u32, height: u32) {
        self.budget.release_bytes(self.bytes);
        self.bytes = 0;
        self.bitmap = None;
        self.drawn &= (self.width, self.height) == (width, height);
        self.width = width;
        self.height = height;
        self.state = DrawState::default();
        self.path.clear();
        self.stack = Vec::new();
        self.skipped_saves = 0;
        self.origin_clean = true;
        self.changed = true;
        self.budget.note_change();
        if width == 0 || height == 0 {
            return;
        }
        if !size_allowed(width, height) {
            log::warn!("a canvas of {width} x {height} is larger than swb allows: no bitmap");
            return;
        }
        let bytes = u64::from(width) * u64::from(height) * 4;
        if !self.budget.reserve_bytes(bytes) {
            log::warn!(
                "the canvases of the document hold too much memory: \
                 no bitmap for {width} x {height}"
            );
            return;
        }
        let Some(mut pixmap) = Pixmap::new(width, height) else {
            self.budget.release_bytes(bytes);
            return;
        };
        if self.opaque {
            pixmap.fill(tiny_skia::Color::BLACK);
        }
        self.bytes = bytes;
        self.bitmap = Some(Arc::new(pixmap));
    }

    /// `reset()`: the bitmap cleared and the state reset, the size kept. The
    /// origin-clean flag stays (Chromium, measured: `reset()` of a tainted
    /// canvas does not make it readable, a new size does).
    pub fn reset(&mut self) {
        let origin_clean = self.origin_clean;
        self.set_size(self.width, self.height);
        self.origin_clean = origin_clean;
    }

    /// The width of the bitmap (the element's `width`).
    pub fn width(&self) -> u32 {
        self.width
    }

    /// The height of the bitmap.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// True for a context made with `{alpha: false}`.
    pub fn opaque(&self) -> bool {
        self.opaque
    }

    /// HTML's origin-clean flag: false after a draw of an image from another
    /// origin ([`ImageSource::origin_clean`]) or of a canvas that is not
    /// origin-clean; the pixels may not be read then.
    pub fn origin_clean(&self) -> bool {
        self.origin_clean
    }

    /// Makes the canvas not origin-clean (a pattern of another origin's
    /// image became a style).
    pub fn taint(&mut self) {
        self.origin_clean = false;
    }

    /// True if the canvas has a bitmap (not empty, within the limits).
    #[cfg(test)]
    pub(crate) fn has_bitmap(&self) -> bool {
        self.bitmap.is_some()
    }

    /// The pixels now, shared: the next draw copies them if the snapshot is
    /// still held.
    pub fn snapshot(&self) -> Option<Arc<Pixmap>> {
        self.bitmap.clone()
    }

    /// The pixels now, and a new transparent (or opaque black) bitmap instead of them; the
    /// state and the path stay (`transferToImageBitmap()`). `None` for a canvas without a
    /// bitmap.
    pub fn take_bitmap(&mut self) -> Option<Arc<Pixmap>> {
        self.bitmap.as_ref()?;
        let mut fresh = Pixmap::new(self.width, self.height)?;
        if self.opaque {
            fresh.fill(tiny_skia::Color::BLACK);
        }
        let old = self.bitmap.replace(Arc::new(fresh));
        self.note_change();
        old
    }

    /// True if the canvas has a size that swb allows but no bitmap: the memory budget was
    /// full when it was made.
    pub fn lacks_bitmap(&self) -> bool {
        self.bitmap.is_none() && size_allowed(self.width, self.height)
    }

    /// True if the bitmap changed since the last [`Canvas::take_changed`].
    pub fn changed(&self) -> bool {
        self.changed
    }

    /// True if the bitmap changed since the last call; clears the flag.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// True once a call changed pixels. Another size makes it false again;
    /// `reset()` and the same size do not (Chrome 159, measured with
    /// `texSubImage2D`).
    pub fn drawn(&self) -> bool {
        self.drawn
    }

    fn note_change(&mut self) {
        self.changed = true;
        self.drawn = true;
        self.budget.note_change();
    }

    /// The drawing state.
    pub fn state(&self) -> &DrawState {
        &self.state
    }

    /// The drawing state, to change its plain values (fill style,
    /// composite operation, smoothing). Use the methods for the checked
    /// ones (`globalAlpha`, the transform).
    pub fn state_mut(&mut self) -> &mut DrawState {
        &mut self.state
    }

    /// `globalAlpha`: values outside 0..=1 and non-finite ones are ignored.
    pub fn set_global_alpha(&mut self, alpha: f64) {
        if alpha.is_finite() && (0.0..=1.0).contains(&alpha) {
            self.state.global_alpha = alpha;
        }
    }

    /// `save()`.
    pub fn save(&mut self) {
        if self.stack.len() >= MAX_SAVE_DEPTH {
            self.skipped_saves += 1;
            return;
        }
        self.stack.push(self.state.clone());
    }

    /// `restore()`: nothing on an empty stack.
    pub fn restore(&mut self) {
        if self.skipped_saves > 0 {
            self.skipped_saves -= 1;
            return;
        }
        if let Some(state) = self.stack.pop() {
            self.state = state;
        }
    }

    /// The depth of the save stack.
    #[cfg(test)]
    pub(crate) fn save_depth(&self) -> usize {
        self.stack.len()
    }

    /// Multiplies the transform by `m` on the right (`transform()`); a
    /// matrix with a non-finite number is ignored. A product that overflows
    /// is kept: a matrix with a non-finite number is singular, so the fills
    /// under it draw nothing (Chromium's result is not measured: no probe
    /// case) until `setTransform`, `restore` or `reset` replaces it.
    pub fn transform(&mut self, m: &Matrix) {
        if m.is_finite() {
            self.state.transform = self.state.transform.then_before(m);
        }
    }

    /// `setTransform()`; a matrix with a non-finite number is ignored.
    pub fn set_transform(&mut self, m: &Matrix) {
        if m.is_finite() {
            self.state.transform = *m;
        }
    }

    /// `translate()`.
    pub fn translate(&mut self, x: f64, y: f64) {
        self.transform(&Matrix::new(1.0, 0.0, 0.0, 1.0, x, y));
    }

    /// `scale()`.
    pub fn scale(&mut self, x: f64, y: f64) {
        self.transform(&Matrix::new(x, 0.0, 0.0, y, 0.0, 0.0));
    }

    /// `rotate()`.
    pub fn rotate(&mut self, angle: f64) {
        if angle.is_finite() {
            self.transform(&Matrix::rotation(angle));
        }
    }

    /// `fillRect()`: the rectangle in the fill style, anti-aliased by
    /// coverage, with the global alpha and the composite operation.
    pub fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        if self.has_effects() {
            let extent =
                normalized(x, y, w, h).and_then(|(x, y, w, h)| self.rect_extent(x, y, w, h));
            self.with_effects(extent, false, &mut |c| c.fill_rect(x, y, w, h));
            return;
        }
        let Some(rect) = normalized(x, y, w, h) else {
            return;
        };
        let m = self.state.transform;
        if m.is_singular() || self.bitmap.is_none() || self.budget.exhausted() {
            return;
        }
        let shape = coverage::rect_shape(rect, &m, (self.width, self.height), true);
        self.fill_shape(&shape);
    }

    /// The device bounds of a rectangle in user space.
    pub(crate) fn rect_extent(&self, x: f64, y: f64, w: f64, h: f64) -> Option<layer::Extent> {
        let m = self.state.transform;
        let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
        layer::extent_of(corners.map(|(x, y)| m.apply(x, y)))
    }

    /// Composites `shape` in the fill style (a color or a gradient) with the
    /// global alpha and the composite operation of the state.
    fn fill_shape(&mut self, shape: &Shape) {
        let style = self.state.fill.clone();
        self.paint_shape(shape, &style, 256);
    }

    /// Composites `shape` in `style` (the fill or the stroke style) with the
    /// global alpha and the composite operation of the state. `alpha_scale`
    /// (out of 256) scales the alpha of a color, after the global alpha
    /// (the width of a hairline); a gradient's coverage instead.
    fn paint_shape(&mut self, shape: &Shape, style: &FillStyle, alpha_scale: u32) {
        let op = self.state.composite;
        let ga = self.state.global_alpha;
        if let Some(pattern) = style.pattern.clone() {
            self.paint_pattern(shape, &pattern, alpha_scale);
            return;
        }
        if let Some(gradient) = style.gradient.clone() {
            let Some(inverse) = self.state.transform.inverse() else {
                return;
            };
            let paint = gradient.0.paint(inverse);
            if paint.is_empty() {
                // Nothing is painted: only an unbounded operation changes
                // the bitmap (it clears what the shape does not cover).
                if op.unbounded() {
                    self.draw(shape, op, 1, 255, |_, _| Source::TRANSPARENT);
                }
                return;
            }
            let (sx0, sy0, sx1, sy1) = shape.bounds();
            let (cx0, cy0, cx1, cy1) = self.clip_bounds();
            let pixels = area(sx0.max(cx0), sy0.max(cy0), sx1.min(cx1), sy1.min(cy1));
            let sources = paint.sources(ga, op.uses_float(), pixels);
            let mask = u8::try_from((alpha_scale * 255) >> 8).unwrap_or(u8::MAX);
            if op == Composite::SourceOver
                && !image::force_general_path()
                && self.paint_graded(shape, &sources, paint.weight(), mask)
            {
                return;
            }
            self.draw(shape, op, paint.weight(), mask, |x, y| sources.at(x, y));
            return;
        }
        let src = if alpha_scale >= 256 {
            Source::new(style.color, ga)
        } else {
            Source::scaled(style.color, ga, alpha_scale)
        };
        // The game's form: whole pixels of an opaque color, source-over,
        // without a clip or inside a clip of whole pixels.
        if op == Composite::SourceOver
            && src.opaque()
            && let Shape::Rect { x, y } = shape
            && x.whole()
            && y.whole()
        {
            match self.state.clip.as_ref().map(|c| &*c.0) {
                None => {
                    self.fill_whole(x, y, src.premul);
                    return;
                }
                Some(clip) if clip.is_whole() => {
                    let (cx0, cy0, cx1, cy1) = clip.bounds();
                    if let Some((x, y)) = x.clamped(cx0, cx1).zip(y.clamped(cy0, cy1)) {
                        self.fill_whole(&x, &y, src.premul);
                    }
                    return;
                }
                Some(_) => {}
            }
        }
        self.draw(shape, op, 1, 255, |_, _| src);
    }

    /// The fast path of a gradient fill with `source-over` (the hit flash of
    /// the voxel game, M23 step 6), with no clip or a clip of whole pixels:
    /// the pixels of [`Canvas::draw`], with the float form of each source
    /// ([`gradient::Sources::graded_at`]) blended by
    /// [`composite::graded_source_over`], as `draw` blends it through
    /// [`composite::blend`], without the bytes of the source that this
    /// operation does not read. The bytes, the work and the budget check are
    /// `draw`'s (the test `the_gradient_fast_path_equals_the_general_path`).
    /// Returns false, having done nothing, for a draw under another clip.
    fn paint_graded(
        &mut self,
        shape: &Shape,
        sources: &gradient::Sources<'_, '_>,
        weight: u64,
        mask: u8,
    ) -> bool {
        if self.state.clip.as_ref().is_some_and(|c| !c.0.is_whole()) {
            return false;
        }
        let (sx0, sy0, sx1, sy1) = shape.bounds();
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let (x0, y0, x1, y1) = (sx0.max(cx0), sy0.max(cy0), sx1.min(cx1), sy1.min(cy1));
        let cost = self.draw_cost(shape, Composite::SourceOver, weight);
        if cost == 0 || !self.budget.spend_work(cost) {
            return true;
        }
        let width = self.width as usize;
        let Some(data) = self.pixels_mut() else {
            return true;
        };
        let (dest, _) = data.as_chunks_mut::<4>();
        let mut offsets = vec![None; x1.saturating_sub(x0) as usize];
        for y in y0..y1 {
            let base = y as usize * width;
            let Some(row) = dest.get_mut(base + x0 as usize..base + x1 as usize) else {
                continue;
            };
            sources.offsets(x0, y, &mut offsets);
            for ((d, x), t) in row.iter_mut().zip(x0..).zip(&offsets) {
                let c = scaled(shape.at(x, y), mask);
                if c == 0 {
                    continue;
                }
                if let Some(t) = *t {
                    *d = composite::graded_source_over(sources.graded_at(t, x, y), *d, c);
                }
            }
        }
        self.note_change();
        true
    }

    /// [`Canvas::paint_shape`] with a pattern.
    fn paint_pattern(&mut self, shape: &Shape, pattern: &PatternRef, alpha_scale: u32) {
        let op = self.state.composite;
        let transform = self.state.transform;
        let paint = pattern.0.paint(&transform, self.state.smoothing);
        let Some(paint) = paint else {
            if op.unbounded() {
                self.draw(shape, op, 1, 255, |_, _| Source::TRANSPARENT);
            }
            return;
        };
        let alpha = self.state.global_alpha as f32;
        let float = op.uses_float();
        let mask = u8::try_from((alpha_scale * 255) >> 8).unwrap_or(u8::MAX);
        self.draw(shape, op, PATTERN_WEIGHT, mask, |x, y| {
            paint.at(x, y, alpha, float)
        });
    }

    /// `clearRect()`: the pixels of the rectangle with its edges rounded to
    /// whole pixels (half up) become transparent black (opaque black for an
    /// opaque canvas), whatever the global alpha and the composite
    /// operation.
    pub fn clear_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let Some(rect) = normalized(x, y, w, h) else {
            return;
        };
        let m = self.state.transform;
        if m.is_singular() || self.bitmap.is_none() || self.budget.exhausted() {
            return;
        }
        let shape = coverage::rect_shape(rect, &m, (self.width, self.height), false);
        let clear = if self.opaque { [0, 0, 0, 255] } else { [0; 4] };
        let clip = self.state.clip.clone();
        match &shape {
            Shape::Empty => {}
            Shape::Rect { x, y } if clip.is_none() => {
                let all = x.first == 0
                    && y.first == 0
                    && x.last + 1 == self.width
                    && y.last + 1 == self.height;
                if all && clear == [0; 4] && !image::force_general_path() {
                    self.clear_all();
                } else {
                    self.fill_whole(x, y, clear);
                }
            }
            _ => {
                // Under a clip, or a rotated rectangle: the pixels the shape
                // covers and the clip admits; a clip's partial coverage
                // mixes the cleared color in.
                let (sx0, sy0, sx1, sy1) = shape.bounds();
                let (cx0, cy0, cx1, cy1) = self.clip_bounds();
                let (x0, y0, x1, y1) = (sx0.max(cx0), sy0.max(cy0), sx1.min(cx1), sy1.min(cy1));
                let width = self.width;
                if !self.budget.spend_work(area(x0, y0, x1, y1)) {
                    return;
                }
                let Some(data) = self.pixels_mut() else {
                    return;
                };
                for y in y0..y1 {
                    for x in x0..x1 {
                        if shape.at(x, y) == 0 {
                            continue;
                        }
                        let k = clip.as_ref().map_or(255, |c| c.0.at(x, y));
                        match k {
                            0 => {}
                            255 => put(data, width, x, y, clear),
                            k => {
                                if let Some(d) = get(data, width, x, y) {
                                    put(data, width, x, y, mix(d, clear, k));
                                }
                            }
                        }
                    }
                }
                self.note_change();
            }
        }
    }

    /// The pixels that the clip admits: `(x0, y0, x1, y1)`, exclusive ends
    /// (the whole bitmap without a clip).
    fn clip_bounds(&self) -> (u32, u32, u32, u32) {
        self.state
            .clip
            .as_ref()
            .map_or((0, 0, self.width, self.height), |c| c.0.bounds())
    }

    /// Makes the whole bitmap transparent black (a `clearRect` of all of
    /// it, the first call of a game's frame): a fill of zeros, or, while a
    /// frame's snapshot holds the pixels, a new zeroed bitmap instead of a
    /// copy that the fill would overwrite. The work is that of
    /// [`Canvas::fill_whole`], spent before anything is allocated: past the
    /// budget nothing happens and nothing is allocated. If no new bitmap can
    /// be made, the pixels are copied and zeroed as `fill_whole` does.
    fn clear_all(&mut self) {
        let (width, height) = (self.width, self.height);
        if !self.budget.spend_work(area(0, 0, width, height)) {
            return;
        }
        let Some(bitmap) = self.bitmap.as_mut() else {
            return;
        };
        match Arc::get_mut(bitmap) {
            Some(pixmap) => pixmap.data_mut().fill(0),
            None => match Pixmap::new(width, height) {
                Some(pixmap) => *bitmap = Arc::new(pixmap),
                None => Arc::make_mut(bitmap).data_mut().fill(0),
            },
        }
        self.note_change();
    }

    /// Sets the pixels of the spans `x` by `y` to the premultiplied `px`.
    fn fill_whole(&mut self, x: &coverage::Axis, y: &coverage::Axis, px: [u8; 4]) {
        let width = self.width as usize;
        let cost = area(x.first, y.first, x.last + 1, y.last + 1);
        if !self.budget.spend_work(cost) {
            return;
        }
        let Some(data) = self.pixels_mut() else {
            return;
        };
        let (x0, x1) = (x.first as usize, x.last as usize + 1);
        for row in y.first as usize..=y.last as usize {
            let start = (row * width + x0) * 4;
            let end = (row * width + x1) * 4;
            if let Some(span) = data.get_mut(start..end) {
                for p in span.as_chunks_mut::<4>().0 {
                    p.copy_from_slice(&px);
                }
            }
        }
        self.note_change();
    }

    /// The work of [`Canvas::draw`] of `shape` with `op` and `weight`. An
    /// unbounded operation clears the pixels outside the shape: the work is
    /// the whole bitmap (a plain fill there), the per-pixel blend only the
    /// shape's bounds.
    fn draw_cost(&self, shape: &Shape, op: Composite, weight: u64) -> u64 {
        let (sx0, sy0, sx1, sy1) = shape.bounds();
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let inside = area(sx0.max(cx0), sy0.max(cy0), sx1.min(cx1), sy1.min(cy1));
        if op.unbounded() {
            area(cx0, cy0, cx1, cy1)
        } else {
            inside
        }
        .saturating_add(inside.saturating_mul(weight.saturating_sub(1)))
    }

    /// Composites the source of each pixel (`source_at(x, y)`) with `op` over
    /// the pixels that `shape` covers (and, for an unbounded operation, over
    /// all others with a transparent source). `weight` (at least 1) is the
    /// work of one pixel's source in units of a solid fill's pixel: the draw
    /// costs the shape's bounds times `weight` of the task's budget. `mask`
    /// scales the coverage of every pixel (255: not at all; the global alpha
    /// of an image).
    fn draw(
        &mut self,
        shape: &Shape,
        op: Composite,
        weight: u64,
        mask: u8,
        mut source_at: impl FnMut(u32, u32) -> Source,
    ) {
        let (width, height) = (self.width, self.height);
        let unbounded = op.unbounded();
        let (sx0, sy0, sx1, sy1) = shape.bounds();
        let clip_box = self.clip_bounds();
        let (x0, y0, x1, y1) = (
            sx0.max(clip_box.0),
            sy0.max(clip_box.1),
            sx1.min(clip_box.2),
            sy1.min(clip_box.3),
        );
        let cost = self.draw_cost(shape, op, weight);
        if cost == 0 || !self.budget.spend_work(cost) {
            return;
        }
        // The clip's own pixel coverage, if it is not a rectangle of whole
        // pixels (the bounds above are all such a clip needs).
        let clip = self.state.clip.clone();
        let mask_clip = clip.as_ref().map(|c| &*c.0).filter(|c| !c.is_whole());
        let Some(data) = self.pixels_mut() else {
            return;
        };
        if unbounded {
            if mask_clip.is_none() && clip_box == (0, 0, width, height) {
                clear_outside(data, (width, height), (x0, y0, x1, y1));
            } else {
                clear_in_clip(data, width, clip_box, (x0, y0, x1, y1), mask_clip);
            }
        }
        for y in y0..y1 {
            for x in x0..x1 {
                let k = mask_clip.map_or(255, |c| c.at(x, y));
                if k == 0 {
                    continue;
                }
                let mut c = scaled(shape.at(x, y), mask);
                if c == 0 && !unbounded {
                    continue;
                }
                let Some(d) = get(data, width, x, y) else {
                    continue;
                };
                if !unbounded {
                    c = scaled(c, k);
                    if c == 0 {
                        continue;
                    }
                }
                let mut out = if unbounded && c < 255 {
                    let outside = composite::blend(op, &Source::TRANSPARENT, d, 255);
                    if c == 0 {
                        outside
                    } else {
                        let inside = composite::blend(op, &source_at(x, y), d, 255);
                        mix(outside, inside, c)
                    }
                } else {
                    composite::blend(op, &source_at(x, y), d, c)
                };
                if unbounded && k < 255 {
                    out = mix(d, out, k);
                }
                put(data, width, x, y, out);
            }
        }
        self.note_change();
    }

    /// The pixels, for writing (copied first if a snapshot holds them).
    fn pixels_mut(&mut self) -> Option<&mut [u8]> {
        self.bitmap
            .as_mut()
            .map(|bitmap| Arc::make_mut(bitmap).data_mut())
    }

    /// `getImageData()`: the straight RGBA of the rectangle at `(sx, sy)`
    /// of `w` by `h` pixels into `out` (`w * h * 4` bytes), which the
    /// caller gives zeroed (a fresh `vec![0; n]`): pixels outside the bitmap,
    /// and all pixels past the work budget, stay transparent black. The
    /// buffer is not cleared here, so a loop of reads past the budget costs
    /// no second pass over it.
    pub fn read_pixels(&self, sx: i64, sy: i64, w: u32, h: u32, out: &mut [u8]) {
        let Some(bitmap) = &self.bitmap else {
            return;
        };
        let data = bitmap.data();
        let Some(span) = Span::clip(sx, sy, w, h, self.width, self.height) else {
            return;
        };
        if !self
            .budget
            .spend_work(u64::from(span.w) * u64::from(span.h))
        {
            return;
        }
        for row in 0..span.h {
            for col in 0..span.w {
                let (bx, by) = (span.bx + col, span.by + row);
                let (ox, oy) = (span.ox + col, span.oy + row);
                let Some(p) = get(data, self.width, bx, by) else {
                    continue;
                };
                let i = (oy as usize * w as usize + ox as usize) * 4;
                if let Some(o) = out.get_mut(i..i + 4) {
                    o.copy_from_slice(&color::straight(p));
                }
            }
        }
    }

    /// `putImageData()`: writes the straight RGBA `data` of an image of
    /// `w` by `h` pixels at `(dx, dy)`, only its part `dirty` (x, y, width,
    /// height in the image, after the standard's normalization), replacing
    /// the pixels (no alpha, composite operation, transform or clip).
    pub fn write_pixels(
        &mut self,
        data: &[u8],
        (w, h): (u32, u32),
        (dx, dy): (i64, i64),
        dirty: (i64, i64, i64, i64),
    ) {
        let (mut x, mut y, mut dw, mut dh) = dirty;
        if dw < 0 {
            x = x.saturating_add(dw);
            dw = dw.saturating_neg();
        }
        if dh < 0 {
            y = y.saturating_add(dh);
            dh = dh.saturating_neg();
        }
        if x < 0 {
            dw = dw.saturating_add(x);
            x = 0;
        }
        if y < 0 {
            dh = dh.saturating_add(y);
            y = 0;
        }
        dw = dw.min(i64::from(w).saturating_sub(x));
        dh = dh.min(i64::from(h).saturating_sub(y));
        if dw <= 0 || dh <= 0 {
            return;
        }
        let (Ok(dw), Ok(dh)) = (u32::try_from(dw), u32::try_from(dh)) else {
            return;
        };
        let Some(span) = Span::clip(
            dx.saturating_add(x),
            dy.saturating_add(y),
            dw,
            dh,
            self.width,
            self.height,
        ) else {
            return;
        };
        let canvas_width = self.width;
        if self.bitmap.is_none()
            || !self
                .budget
                .spend_work(u64::from(span.w) * u64::from(span.h))
        {
            return;
        }
        let Some(pixels) = self.pixels_mut() else {
            return;
        };
        // `x`, `y` are in 0..w, 0..h here.
        let (ix0, iy0) = (x as u64, y as u64);
        for row in 0..span.h {
            for col in 0..span.w {
                let ix = ix0 + u64::from(span.ox + col);
                let iy = iy0 + u64::from(span.oy + row);
                let i = ((iy * u64::from(w) + ix) * 4) as usize;
                let Some(s) = data.get(i..i + 4) else {
                    continue;
                };
                let px = color::premultiplied([s[0], s[1], s[2], s[3]]);
                put(pixels, canvas_width, span.bx + col, span.by + row, px);
            }
        }
        self.note_change();
    }
}

/// A rectangle of `w` by `h` at `(x, y)` (bitmap coordinates, maybe
/// outside) clipped to a bitmap: `(bx, by)` is its first pixel in the
/// bitmap, `(ox, oy)` the same pixel relative to the rectangle.
struct Span {
    bx: u32,
    by: u32,
    ox: u32,
    oy: u32,
    w: u32,
    h: u32,
}

impl Span {
    fn clip(x: i64, y: i64, w: u32, h: u32, width: u32, height: u32) -> Option<Span> {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = x.saturating_add(i64::from(w)).min(i64::from(width));
        let y1 = y.saturating_add(i64::from(h)).min(i64::from(height));
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Span {
            bx: u32::try_from(x0).ok()?,
            by: u32::try_from(y0).ok()?,
            ox: u32::try_from(x0 - x).ok()?,
            oy: u32::try_from(y0 - y).ok()?,
            w: u32::try_from(x1 - x0).ok()?,
            h: u32::try_from(y1 - y0).ok()?,
        })
    }
}

/// The rectangle with a positive size, or `None` if a number is not finite
/// or a side is 0.
fn normalized(x: f64, y: f64, w: f64, h: f64) -> Option<(f64, f64, f64, f64)> {
    if ![x, y, w, h].iter().all(|v| v.is_finite()) || w == 0.0 || h == 0.0 {
        return None;
    }
    let (x, w) = if w < 0.0 { (x + w, -w) } else { (x, w) };
    let (y, h) = if h < 0.0 { (y + h, -h) } else { (y, h) };
    if !(x.is_finite() && y.is_finite()) {
        return None;
    }
    Some((x, y, w, h))
}

/// The pixels of the rectangle from `(x0, y0)` to `(x1, y1)`, exclusive
/// ends (0 for an empty one).
fn area(x0: u32, y0: u32, x1: u32, y1: u32) -> u64 {
    u64::from(x1.saturating_sub(x0)) * u64::from(y1.saturating_sub(y0))
}

/// Makes transparent every pixel of the bitmap outside the rectangle `bounds`
/// (`x0, y0, x1, y1`, exclusive ends). What an unbounded operation does there
/// (source transparent): `blend` gives transparent black for each of them
/// (unit test `unbounded_operations_clear_outside`), so a plain fill of
/// zeros does it.
fn clear_outside(
    data: &mut [u8],
    (width, height): (u32, u32),
    (x0, y0, x1, y1): (u32, u32, u32, u32),
) {
    let row_bytes = width as usize * 4;
    if row_bytes == 0 {
        return;
    }
    let empty = x1 <= x0 || y1 <= y0;
    let (left, right) = (x0 as usize * 4, (x1 as usize * 4).min(row_bytes));
    for (y, row) in data
        .chunks_exact_mut(row_bytes)
        .enumerate()
        .take(height as usize)
    {
        if empty || y < y0 as usize || y >= y1 as usize {
            row.fill(0);
        } else {
            if let Some(part) = row.get_mut(..left) {
                part.fill(0);
            }
            if let Some(part) = row.get_mut(right..) {
                part.fill(0);
            }
        }
    }
}

/// Clears the pixel `(x, y)` by the clip coverage `k`: a partial coverage
/// mixes the cleared pixel in, 0 keeps the pixel.
fn clip_clear_pixel(data: &mut [u8], width: u32, (x, y): (u32, u32), k: u8) {
    match k {
        0 => {}
        255 => put(data, width, x, y, [0; 4]),
        k => {
            if let Some(d) = get(data, width, x, y) {
                put(data, width, x, y, mix(d, [0; 4], k));
            }
        }
    }
}

/// Clears the pixels of the clip's bounds `clip_box` that are outside the
/// rectangle `inner` (both `x0, y0, x1, y1` with exclusive ends, `inner`
/// inside `clip_box` or empty): what an unbounded operation does there,
/// under a clip (`mask`: its pixel coverage if it has one).
fn clear_in_clip(
    data: &mut [u8],
    width: u32,
    (cx0, cy0, cx1, cy1): (u32, u32, u32, u32),
    (x0, y0, x1, y1): (u32, u32, u32, u32),
    mask: Option<&clip::Clip>,
) {
    for y in cy0..cy1 {
        let inner = y >= y0 && y < y1 && x1 > x0;
        let spans = if inner {
            [(cx0, x0.max(cx0)), (x1.min(cx1), cx1)]
        } else {
            [(cx0, cx1), (0, 0)]
        };
        for (a, b) in spans {
            match mask {
                None => {
                    let start = (y as usize * width as usize + a as usize) * 4;
                    let end = (y as usize * width as usize + b as usize) * 4;
                    if let Some(span) = data.get_mut(start..end) {
                        span.fill(0);
                    }
                }
                Some(mask) => {
                    for x in a..b {
                        clip_clear_pixel(data, width, (x, y), mask.at(x, y));
                    }
                }
            }
        }
    }
}

/// The pixel `(x, y)` of the premultiplied bytes of a bitmap `width` wide.
#[inline]
fn get(data: &[u8], width: u32, x: u32, y: u32) -> Option<[u8; 4]> {
    let i = (y as usize * width as usize + x as usize) * 4;
    let p = data.get(i..i + 4)?;
    Some([p[0], p[1], p[2], p[3]])
}

/// Sets the pixel `(x, y)`.
#[inline]
fn put(data: &mut [u8], width: u32, x: u32, y: u32, px: [u8; 4]) {
    let i = (y as usize * width as usize + x as usize) * 4;
    if let Some(p) = data.get_mut(i..i + 4) {
        p.copy_from_slice(&px);
    }
}

/// The coverage `c` times `mask`, over 255 (truncated): `mask` for a full
/// coverage.
#[inline]
fn scaled(c: u8, mask: u8) -> u8 {
    if mask == 255 {
        c
    } else {
        u8::try_from(u32::from(c) * u32::from(mask) / 255).unwrap_or(u8::MAX)
    }
}

/// `outside + (inside - outside) * c / 255`, per channel, rounded.
fn mix(outside: [u8; 4], inside: [u8; 4], c: u8) -> [u8; 4] {
    let c = u32::from(c);
    let mut out = [0u8; 4];
    for i in 0..4 {
        let v = (u32::from(inside[i]) * c + u32::from(outside[i]) * (255 - c) + 127) / 255;
        out[i] = u8::try_from(v.min(255)).unwrap_or(u8::MAX);
    }
    out
}

#[cfg(test)]
mod tests;
