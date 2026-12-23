//! Text of the 2D context (ADR 0051 section 13; HTML "text styles" and
//! "drawing text to the bitmap",
//! <https://html.spec.whatwg.org/multipage/canvas.html#text-styles>): the
//! state (`font`, `textAlign`, `textBaseline`, `direction`) and `fillText`.
//!
//! The text is shaped with swb's text stack ([`swb_text::FontContext`]:
//! font matching with the document's web faces and the system fallback,
//! itemization, shaping), so the canvas has the glyphs and advances that
//! HTML text has. The rules are Chromium's, measured (the cases `text-*` and
//! `font-*` of `tools/probes/canvas-2d.json`): the x position is not rounded
//! (the glyph masks are placed on quarter pixels, as the page's text is);
//! the baseline is rounded half up in device space; a newline or tab is a
//! space; a `maxWidth` narrower than the text compresses it horizontally; 0
//! or less draws nothing; the text is drawn in the fill style with the
//! global alpha, the composite operation and the clip as any shape.
//!
//! Under a transform that only translates or scales evenly the glyphs are
//! the masks of the font at the device size (crisp for a bitmap font); under
//! any other transform, a compression by `maxWidth` or a huge size, they are
//! the outlines of the glyphs filled as a path.

use std::rc::Rc;
use std::sync::Arc;

use swb_text::{
    FamilyName, FontContext, FontId, FontQuery, FontStyle, GenericFamily, GlyphId, GlyphMask,
    OutlineSegment, ShapeOptions, Smoothing,
};

use crate::coverage::{Coverage, Shape};
use crate::path::{Path, Pt};
use crate::raster::FillRule;
use crate::{Canvas, Composite, DrawState, Matrix};

/// The work of shaping and placing one character, in solid pixels (about
/// 70 ns).
const CHAR_WORK: u64 = 24;

/// The work of one point of a glyph outline that a draw turns into path
/// points.
const OUTLINE_POINT_WORK: u64 = 8;

/// The largest device size at which the masks of the font are used; larger
/// glyphs are drawn from their outlines (a mask has at most 4,096 pixels a
/// side).
const MAX_MASK_SIZE: f64 = 2048.0;

/// One family of a `font` value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Family {
    /// A family name.
    Named(Arc<str>),
    /// A generic family.
    Generic(GenericFamily),
}

/// The `font-style` of a `font` value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slant {
    /// `normal`.
    Normal,
    /// `italic`.
    Italic,
    /// `oblique`.
    Oblique,
}

/// The value of `font`: what selects and sizes the font.
#[derive(Clone, Debug, PartialEq)]
pub struct FontSpec {
    /// `font-style`.
    pub slant: Slant,
    /// `font-variant: small-caps` (parsed, not drawn).
    pub small_caps: bool,
    /// `font-weight`.
    pub weight: f32,
    /// `font-stretch` in percent.
    pub stretch: f32,
    /// The size in px.
    pub size: f32,
    /// The families, in order.
    pub families: Vec<Family>,
    /// What the getter of `font` returns.
    pub text: String,
}

impl FontSpec {
    /// The initial `font`: `10px sans-serif`.
    pub fn initial() -> FontSpec {
        FontSpec {
            slant: Slant::Normal,
            small_caps: false,
            weight: 400.0,
            stretch: 100.0,
            size: 10.0,
            families: vec![Family::Generic(GenericFamily::SansSerif)],
            text: "10px sans-serif".to_owned(),
        }
    }

    /// Runs `f` with the query of the text crate for this font.
    pub fn with_query<R>(&self, f: impl FnOnce(&FontQuery<'_>) -> R) -> R {
        let names: Vec<FamilyName<'_>> = self
            .families
            .iter()
            .map(|family| match family {
                Family::Named(name) => FamilyName::Named(name),
                Family::Generic(generic) => FamilyName::Generic(*generic),
            })
            .collect();
        let query = FontQuery {
            families: &names,
            weight: self.weight,
            style: match self.slant {
                Slant::Normal => FontStyle::Normal,
                Slant::Italic => FontStyle::Italic,
                Slant::Oblique => FontStyle::Oblique,
            },
            stretch: self.stretch,
            variations: &[],
            size: Some(self.size),
            language: None,
        };
        f(&query)
    }
}

/// `textAlign`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextAlign {
    /// `start` (the default).
    #[default]
    Start,
    /// `end`.
    End,
    /// `left`.
    Left,
    /// `right`.
    Right,
    /// `center`.
    Center,
}

impl TextAlign {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<TextAlign> {
        Some(match name {
            "start" => TextAlign::Start,
            "end" => TextAlign::End,
            "left" => TextAlign::Left,
            "right" => TextAlign::Right,
            "center" => TextAlign::Center,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            TextAlign::Start => "start",
            TextAlign::End => "end",
            TextAlign::Left => "left",
            TextAlign::Right => "right",
            TextAlign::Center => "center",
        }
    }
}

/// `textBaseline`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextBaseline {
    /// `top`.
    Top,
    /// `hanging`.
    Hanging,
    /// `middle`.
    Middle,
    /// `alphabetic` (the default).
    #[default]
    Alphabetic,
    /// `ideographic`.
    Ideographic,
    /// `bottom`.
    Bottom,
}

impl TextBaseline {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<TextBaseline> {
        Some(match name {
            "top" => TextBaseline::Top,
            "hanging" => TextBaseline::Hanging,
            "middle" => TextBaseline::Middle,
            "alphabetic" => TextBaseline::Alphabetic,
            "ideographic" => TextBaseline::Ideographic,
            "bottom" => TextBaseline::Bottom,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            TextBaseline::Top => "top",
            TextBaseline::Hanging => "hanging",
            TextBaseline::Middle => "middle",
            TextBaseline::Alphabetic => "alphabetic",
            TextBaseline::Ideographic => "ideographic",
            TextBaseline::Bottom => "bottom",
        }
    }

    /// The distance from the alignment point at `y` down to the baseline of
    /// the text (the y of the baseline is `y` plus this), from the em box of
    /// the font: its top is `(ascent - descent + size) / 2` above the
    /// baseline (the ascent and descent rounded as the page's line boxes
    /// round them), its middle `(ascent - descent) / 2`, its bottom
    /// `(descent - ascent + size) / 2` below the baseline minus the size.
    /// `hanging` is 0.8 of the top. Measured: this gives Chromium's rows
    /// for 8 px Press Start 2P (ascent 8, descent 0: `top` 8, `hanging`
    /// 6.4, `middle` 4, the others 0) and for the 16 px and 8 px
    /// `monospace` (`top` 12 and 6); the other system fonts differ by 1 or
    /// 2 px (ADR 0051 section 13).
    fn offset(self, ascent: f64, descent: f64, size: f64) -> f64 {
        let top = f64::midpoint(ascent - descent, size);
        match self {
            TextBaseline::Top => top,
            TextBaseline::Hanging => top * 0.8,
            TextBaseline::Middle => (ascent - descent) / 2.0,
            TextBaseline::Alphabetic => 0.0,
            TextBaseline::Ideographic | TextBaseline::Bottom => top - size,
        }
    }
}

/// `direction`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextDirection {
    /// `ltr` (the default).
    #[default]
    Ltr,
    /// `rtl`.
    Rtl,
    /// `inherit`: the canvas element's `direction`.
    Inherit,
}

impl TextDirection {
    /// The value of a name; `None` for other strings (case matters).
    pub fn from_name(name: &str) -> Option<TextDirection> {
        Some(match name {
            "ltr" => TextDirection::Ltr,
            "rtl" => TextDirection::Rtl,
            "inherit" => TextDirection::Inherit,
            _ => return None,
        })
    }

    /// The name.
    pub fn name(self) -> &'static str {
        match self {
            TextDirection::Ltr => "ltr",
            TextDirection::Rtl => "rtl",
            TextDirection::Inherit => "inherit",
        }
    }
}

/// The text part of the drawing state.
#[derive(Clone, Debug, PartialEq)]
pub struct TextState {
    /// `font`.
    pub font: Rc<FontSpec>,
    /// `textAlign`.
    pub align: TextAlign,
    /// `textBaseline`.
    pub baseline: TextBaseline,
    /// `direction`.
    pub direction: TextDirection,
}

impl Default for TextState {
    fn default() -> TextState {
        TextState {
            font: Rc::new(FontSpec::initial()),
            align: TextAlign::Start,
            baseline: TextBaseline::Alphabetic,
            direction: TextDirection::Ltr,
        }
    }
}

/// One positioned glyph, relative to the pen at the start of the text on the
/// baseline (y down).
struct Glyph {
    id: GlyphId,
    x: f32,
    y: f32,
}

/// The glyphs of one font.
struct Run {
    font: FontId,
    glyphs: Vec<Glyph>,
}

/// Shaped text.
struct Laid {
    advance: f32,
    ascent: f32,
    descent: f32,
    runs: Vec<Run>,
}

/// Shapes `text` in the font of `spec`: itemized by font (which asks the
/// font context for the web faces that the text needs), shaped run by run.
/// The ascent and descent are those of the primary font, rounded to whole px
/// as the page's line boxes at one device pixel per CSS px.
fn lay_out(fonts: &mut FontContext, spec: &FontSpec, text: &str) -> Laid {
    // The bitmap has one pixel per CSS px on every screen.
    let page_scale = fonts.device_scale();
    fonts.set_device_scale(1.0);
    let laid = spec.with_query(|query| {
        let items = fonts.itemize(text, query);
        let primary = fonts.select(query);
        let metrics = fonts.metrics(primary, spec.size);
        let options = ShapeOptions::default();
        let mut pen = 0.0f32;
        let mut runs = Vec::with_capacity(items.len());
        for item in items {
            let Some(part) = text.get(item.range.clone()) else {
                continue;
            };
            let shaped = fonts.shape(item.font, spec.size, part, &options);
            let mut x = pen;
            let mut glyphs = Vec::with_capacity(shaped.glyphs.len());
            for g in &shaped.glyphs {
                glyphs.push(Glyph {
                    id: g.glyph,
                    x: x + g.x_offset,
                    y: -g.y_offset,
                });
                x += g.x_advance;
            }
            pen += shaped.advance;
            runs.push(Run {
                font: item.font,
                glyphs,
            });
        }
        Laid {
            advance: pen,
            ascent: metrics.ascent.round(),
            descent: metrics.descent.round(),
            runs,
        }
    });
    fonts.set_device_scale(page_scale);
    laid
}

/// Where the glyphs go: the origin of the pen in user space after the
/// alignment and the baseline, and the horizontal compression.
struct Placement {
    x: f64,
    baseline: f64,
    scale_x: f64,
}

/// `value` rounded half up.
fn half_up(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// The position of the glyph origin `x` in whole pixels and quarters, as the
/// page's text places it.
fn quarter_pixel(x: f32) -> (i64, u8) {
    let floor = x.floor();
    let quarters = ((x - floor) * 4.0).round();
    if quarters >= 4.0 {
        (floor as i64 + 1, 0)
    } else {
        (floor as i64, quarters as u8)
    }
}

/// A glyph mask placed on the bitmap.
struct Placed {
    left: i64,
    top: i64,
    mask: Arc<GlyphMask>,
}

impl Canvas {
    /// `fillText(text, x, y, maxWidth)`: the text in the fill style at
    /// `(x, y)` with the alignment and baseline of the state. `max_width` is
    /// the optional fourth argument. `inherited_rtl` is the canvas element's
    /// `direction` (for `direction = 'inherit'`). Nothing is drawn for a
    /// position that is not finite, a `max_width` that is not a positive
    /// finite number, an empty text, a singular matrix or a task whose work
    /// is used up.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_text(
        &mut self,
        fonts: &mut FontContext,
        text: &str,
        x: f64,
        y: f64,
        max_width: Option<f64>,
        inherited_rtl: bool,
    ) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        if max_width.is_some_and(|w| !(w.is_finite() && w > 0.0)) {
            return;
        }
        let m = self.state.transform;
        if m.is_singular() || self.bitmap.is_none() || self.budget.exhausted() {
            return;
        }
        // HTML: ASCII whitespace is replaced by U+0020.
        let text: String = text
            .chars()
            .map(|c| if c.is_ascii_whitespace() { ' ' } else { c })
            .collect();
        if text.is_empty() {
            return;
        }
        let cost = (text.len() as u64).saturating_mul(CHAR_WORK);
        if cost > self.budget.work_left() {
            self.budget.note_skipped("a fillText");
            return;
        }
        if !self.budget.spend_work(cost) {
            return;
        }
        let state = self.state.text.clone();
        let laid = lay_out(fonts, &state.font, &text);
        if laid.runs.is_empty() {
            return;
        }
        let rtl = match state.direction {
            TextDirection::Ltr => false,
            TextDirection::Rtl => true,
            TextDirection::Inherit => inherited_rtl,
        };
        let advance = f64::from(laid.advance);
        let scale_x = match max_width {
            Some(w) if advance > w => w / advance,
            _ => 1.0,
        };
        let width = advance * scale_x;
        let fraction = match (state.align, rtl) {
            (TextAlign::Left, _) | (TextAlign::Start, false) | (TextAlign::End, true) => 0.0,
            (TextAlign::Right, _) | (TextAlign::End, false) | (TextAlign::Start, true) => 1.0,
            (TextAlign::Center, _) => 0.5,
        };
        let baseline = y + state.baseline.offset(
            f64::from(laid.ascent),
            f64::from(laid.descent),
            f64::from(state.font.size),
        );
        let placement = Placement {
            x: x - width * fraction,
            baseline,
            scale_x,
        };
        let size = f64::from(state.font.size);
        let pictures = laid.runs.iter().any(|run| fonts.has_pictures(run.font));
        if pictures && self.state.composite != Composite::SourceOver {
            self.draw_in_layer(|layer| layer.draw_laid(fonts, &laid, &placement, size));
        } else {
            self.draw_laid(fonts, &laid, &placement, size);
        }
    }

    /// Draws text with emoji on a transparent bitmap and that bitmap on this
    /// one, so that `globalCompositeOperation` sees one source (as in
    /// Chromium, measured).
    fn draw_in_layer(&mut self, draw: impl FnOnce(&mut Canvas)) {
        let work = u64::from(self.width) * u64::from(self.height);
        if !self.budget.spend_work(work) {
            return;
        }
        let mut layer = Canvas::new(self.width, self.height, false, &self.budget);
        layer.state = DrawState {
            global_alpha: 1.0,
            composite: Composite::SourceOver,
            clip: None,
            ..self.state.clone()
        };
        draw(&mut layer);
        let Some(bitmap) = layer.bitmap.clone() else {
            return;
        };
        let source = crate::ImageSource {
            width: self.width,
            height: self.height,
            data: bitmap.data(),
            origin_clean: true,
        };
        let all = [0.0, 0.0, f64::from(self.width), f64::from(self.height)];
        let transform = std::mem::replace(&mut self.state.transform, Matrix::IDENTITY);
        self.draw_image(&source, all, all);
        self.state.transform = transform;
    }

    /// Draws the glyphs of `laid`.
    fn draw_laid(
        &mut self,
        fonts: &mut FontContext,
        laid: &Laid,
        placement: &Placement,
        size: f64,
    ) {
        self.draw_pictures(fonts, laid, placement, size);
        let m = self.state.transform;
        let uniform = m.b == 0.0 && m.c == 0.0 && m.a == m.d && m.a > 0.0;
        if uniform && placement.scale_x == 1.0 && size * m.a <= MAX_MASK_SIZE {
            self.draw_glyph_masks(fonts, laid, placement, size);
        } else {
            self.draw_glyph_outlines(fonts, laid, placement, size);
        }
    }

    /// Draws the glyphs that are pictures (emoji), as `drawImage` does. Of
    /// the fill style, only the alpha of a color has an effect; the
    /// smoothing of images has none (Chromium, measured).
    fn draw_pictures(
        &mut self,
        fonts: &mut FontContext,
        laid: &Laid,
        placement: &Placement,
        size: f64,
    ) {
        let (alpha, smoothing) = (self.state.global_alpha, self.state.smoothing);
        if self.state.fill.gradient.is_none() {
            self.state.global_alpha *= f64::from(self.state.fill.color[3]) / 255.0;
        }
        self.state.smoothing = true;
        for run in &laid.runs {
            if !fonts.has_pictures(run.font) {
                continue;
            }
            for g in &run.glyphs {
                let Some(glyph) = fonts.color_glyph(run.font, g.id, size as f32) else {
                    continue;
                };
                let picture = &*glyph.picture;
                let source = crate::ImageSource {
                    width: picture.width,
                    height: picture.height,
                    data: &picture.data,
                    origin_clean: true,
                };
                self.draw_image(
                    &source,
                    [
                        0.0,
                        0.0,
                        f64::from(picture.width),
                        f64::from(picture.height),
                    ],
                    [
                        placement.x + placement.scale_x * f64::from(g.x),
                        placement.baseline + f64::from(g.y) + f64::from(glyph.top),
                        placement.scale_x * f64::from(glyph.side),
                        f64::from(glyph.side),
                    ],
                );
            }
        }
        self.state.global_alpha = alpha;
        self.state.smoothing = smoothing;
    }

    /// Draws the glyphs as the masks of the font at the device size: the
    /// matrix is a translation and an even scale.
    fn draw_glyph_masks(
        &mut self,
        fonts: &mut FontContext,
        laid: &Laid,
        placement: &Placement,
        size: f64,
    ) {
        let m = self.state.transform;
        let (origin_x, origin_y) = m.apply(placement.x, placement.baseline);
        if !(origin_x.is_finite() && origin_y.is_finite()) {
            return;
        }
        let origin_y = half_up(origin_y);
        let scale = m.a;
        let device_size = (size * scale) as f32;
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let reach = f64::from(device_size);
        // The baseline is far from the bitmap: no glyph reaches it.
        if origin_y - 3.0 * reach > height || origin_y + 2.0 * reach < 0.0 {
            return;
        }
        let [r, g, b] = if let Some(gradient) = &self.state.fill.gradient {
            gradient.0.mean_color()
        } else {
            let [r, g, b, _] = self.state.fill.color;
            [r, g, b]
        };
        let smoothing = Smoothing::for_color(r, g, b);
        let mut placed: Vec<Placed> = Vec::new();
        for run in &laid.runs {
            for g in &run.glyphs {
                let x = origin_x + scale * f64::from(g.x);
                let y = origin_y + (scale * f64::from(g.y)).round();
                if x - reach > width || x + 4.0 * reach < 0.0 || !x.is_finite() {
                    continue;
                }
                let (pixel_x, subpixel) = quarter_pixel(x as f32);
                let mask =
                    fonts.smoothed_glyph_mask(run.font, g.id, device_size, subpixel, smoothing);
                let Some(mask) = mask else {
                    continue;
                };
                placed.push(Placed {
                    left: pixel_x.saturating_add(i64::from(mask.left)),
                    top: (y as i64).saturating_add(i64::from(mask.top)),
                    mask,
                });
            }
        }
        let Some(coverage) = self.masks_coverage(&placed) else {
            return;
        };
        let bytes = coverage.bytes();
        let shape = Shape::Map(coverage);
        self.fill_shape(&shape);
        self.budget.release_bytes(bytes);
    }

    /// The union of the masks as one coverage map over the part of the
    /// bitmap inside the clip's bounds, or `None` if they cover nothing
    /// there or the map does not fit the budgets. The map's bytes are held
    /// until the caller gives them back.
    fn masks_coverage(&self, placed: &[Placed]) -> Option<Coverage> {
        let (cx0, cy0, cx1, cy1) = self.clip_bounds();
        let clip = (
            i64::from(cx0),
            i64::from(cy0),
            i64::from(cx1),
            i64::from(cy1),
        );
        let mut bounds: Option<(i64, i64, i64, i64)> = None;
        for p in placed {
            let right = p.left.saturating_add(i64::from(p.mask.width));
            let bottom = p.top.saturating_add(i64::from(p.mask.height));
            let (x0, y0) = (p.left.max(clip.0), p.top.max(clip.1));
            let (x1, y1) = (right.min(clip.2), bottom.min(clip.3));
            if x1 <= x0 || y1 <= y0 {
                continue;
            }
            bounds = Some(match bounds {
                None => (x0, y0, x1, y1),
                Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
            });
        }
        let (x0, y0, x1, y1) = bounds?;
        let (w, h) = (u32::try_from(x1 - x0).ok()?, u32::try_from(y1 - y0).ok()?);
        let area = u64::from(w) * u64::from(h);
        if area > self.budget.work_left() {
            self.budget.note_skipped("a fillText");
            return None;
        }
        if !self.budget.reserve_bytes(area) {
            self.budget
                .note_skipped("a fillText: the memory of the canvases is used up");
            return None;
        }
        let mut data = vec![0u8; usize::try_from(area).ok()?];
        for p in placed {
            blend_mask(&mut data, (x0, y0, w), p);
        }
        Some(Coverage::new(
            u32::try_from(x0).ok()?,
            u32::try_from(y0).ok()?,
            w,
            h,
            data,
        ))
    }

    /// Draws the glyphs as outlines filled as one path (non-zero), under any
    /// matrix.
    fn draw_glyph_outlines(
        &mut self,
        fonts: &mut FontContext,
        laid: &Laid,
        placement: &Placement,
        size: f64,
    ) {
        let m = self.state.transform;
        let (ox, oy) = m.apply(placement.x, placement.baseline);
        if !(ox.is_finite() && oy.is_finite()) {
            return;
        }
        // Without rotation or shear the baseline is a device pixel row.
        let shift = if m.b == 0.0 && m.c == 0.0 {
            half_up(oy) - oy
        } else {
            0.0
        };
        let reach = size * m.a.abs().max(m.b.abs()).max(m.c.abs()).max(m.d.abs());
        let (width, height) = (f64::from(self.width), f64::from(self.height));
        let mut path = Path::default();
        for run in &laid.runs {
            for g in &run.glyphs {
                // The glyph's origin in device space, to skip what cannot
                // reach the bitmap.
                let (gx, gy) = m.apply(
                    placement.x + placement.scale_x * f64::from(g.x),
                    placement.baseline + f64::from(g.y),
                );
                let gy = gy + shift;
                if !(gx.is_finite() && gy.is_finite())
                    || gx + 4.0 * reach < 0.0
                    || gx - 2.0 * reach > width
                    || gy + 4.0 * reach < 0.0
                    || gy - 4.0 * reach > height
                {
                    continue;
                }
                let Some(outline) = fonts.glyph_outline(run.font, g.id, size as f32) else {
                    continue;
                };
                let before = path.len();
                let map = |px: f32, py: f32| -> Pt {
                    let (lx, ly) = (f64::from(px), f64::from(py));
                    let user_x = placement.x + placement.scale_x * (f64::from(g.x) + lx);
                    let user_y = placement.baseline + f64::from(g.y) + ly;
                    let (dx, dy) = m.apply(user_x, user_y);
                    (dx, dy + shift)
                };
                add_outline(&mut path, &outline, map);
                let added = path.len().saturating_sub(before) as u64;
                if !self
                    .budget
                    .spend_work(added.saturating_mul(OUTLINE_POINT_WORK))
                {
                    return;
                }
            }
        }
        if path.len() == 0 {
            return;
        }
        let Ok((coverage, _)) = self.coverage_of(&path, FillRule::NonZero) else {
            return;
        };
        let Some(coverage) = coverage else {
            return;
        };
        self.fill_shape(&Shape::Map(coverage));
    }
}

#[cfg(test)]
mod tests;

/// Adds the contours of a glyph outline to `path`, each point mapped by
/// `map`.
fn add_outline(path: &mut Path, outline: &[OutlineSegment], map: impl Fn(f32, f32) -> Pt) {
    for segment in outline {
        match *segment {
            OutlineSegment::MoveTo(x, y) => path.move_to(map(x, y)),
            OutlineSegment::LineTo(x, y) => path.line_to(map(x, y)),
            OutlineSegment::QuadTo(cx, cy, x, y) => path.quad_to(map(cx, cy), map(x, y)),
            OutlineSegment::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
                path.cubic_to(map(c1x, c1y), map(c2x, c2y), map(x, y));
            }
            OutlineSegment::Close => path.close(),
        }
    }
}

/// Adds the coverage of the glyph mask `p` to `data`, a map of `w` pixels
/// per row whose top left pixel is `(x0, y0)`: the union of two coverages,
/// `a + b - a * b / 255`.
fn blend_mask(data: &mut [u8], (x0, y0, w): (i64, i64, u32), p: &Placed) {
    let mask = &p.mask;
    let rows = data.len() / (w as usize).max(1);
    for row in 0..i64::from(mask.height) {
        let y = p.top + row - y0;
        if y < 0 || y as usize >= rows {
            continue;
        }
        // Only the columns of the map.
        let first = (x0 - p.left).max(0);
        let last = (x0 + i64::from(w) - p.left).min(i64::from(mask.width));
        for col in first..last {
            let x = p.left + col - x0;
            let src = mask
                .data
                .get(row as usize * mask.width as usize + col as usize)
                .copied()
                .unwrap_or(0);
            if src == 0 {
                continue;
            }
            let Some(dst) = data.get_mut(y as usize * w as usize + x as usize) else {
                continue;
            };
            *dst = if *dst == 0 {
                src
            } else {
                let (a, b) = (u32::from(*dst), u32::from(src));
                u8::try_from(a + b - (a * b + 127) / 255).unwrap_or(u8::MAX)
            };
        }
    }
}
