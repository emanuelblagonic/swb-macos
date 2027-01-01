//! An estimate of the work of drawing an SVG image from its display list, before it is
//! drawn.
//!
//! The estimate of the image ([`super::cost`]) comes from what usvg read. Style sheets can
//! paint more than that, and usvg knows no text; what they cost is counted here, with the
//! same weights. An image that costs much more than its estimate is drawn without what only
//! swb knows. (The rasterizer leaves out single shapes when its budget ends, which would show
//! a part of a chart: for an image its budget is larger than what fits here.)

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use swb_layout::svg::{ClipPath, ClipRegion, DrawPaint, PatternPaint, SvgDrawItem};
use swb_layout::{GroupTransform, Matrix, Point, PositionedGlyph, Rect};
use swb_text::{
    FontContext, FontId, GlyphId, MASK_CACHE_BUDGET, MAX_CACHED_MASK_PIXELS, MAX_CACHED_MASKS,
    OutlineSegment,
};

use crate::display_list::{DisplayItem, SvgText, path_bounds};
use crate::filter;
use crate::inline_svg;
use crate::mask::MaskLayerImage;
use crate::path_cost::{BLEND, PATH, outline_charge};
use crate::raster::{outline_work, pattern_tile, pixel_work, subpixel_position};

/// The work of a pixel of a color pass of a filter ([`filter::work`]).
const FILTER_PASS: f64 = 8.0;

/// The work of making the mask of a glyph: for each segment of its outline, for the side of
/// the mask, for each segment along it, and for each pixel. It was measured with Latin text
/// (12 µs at 5 px, 31 µs at 24 px, 120 µs at 100 px) and with ideographs (29, 85 and 309 µs).
/// Masks that are not kept are made for each glyph.
const MASK_SEGMENT: f64 = 600.0;
const MASK_SIDE: f64 = 3_500.0;
const MASK_SIDE_SEGMENT: f64 = 50.0;
const MASK_PIXEL: f64 = 24.0;

/// How much longer the mask of a stroke takes than that of a fill.
const STROKE_MASK: f64 = 2.0;

/// The font size at which the outlines of glyphs are measured.
const MEASURED_SIZE: f32 = 100.0;

/// The deepest patterns in patterns and masks in masks that are looked at; the rasterizer
/// draws fewer.
const MAX_DEPTH: usize = 32;

/// True if drawing `items` with `scale` pixels for a CSS px into a target of `size` pixels
/// takes at most the work `most`.
pub(super) fn fits(
    items: &[DisplayItem],
    (scale, size): (f32, (u32, u32)),
    most: f64,
    fonts: &FontContext,
) -> bool {
    let mut count = Count {
        fonts,
        glyphs: HashMap::new(),
        masks: HashSet::new(),
        mask_pixels: 0.0,
        tile: None,
        left: most,
        depth: 0,
    };
    let area = Rect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
    let space = Matrix::new(scale, 0.0, 0.0, scale, 0.0, 0.0);
    count.items(items, area, space)
}

/// A glyph in one shape: its font, the glyph, the matrix and the stroke, and where it is in
/// its pixel.
type Shape = (FontId, GlyphId, [u32; 5], [u8; 2]);

/// The outline of a glyph for a font size of 1: its width, its height and its segments.
#[derive(Clone, Copy)]
struct Outline {
    width: f32,
    height: f32,
    segments: f64,
}

struct Count<'a> {
    fonts: &'a FontContext,
    glyphs: HashMap<(FontId, GlyphId), Outline>,
    /// The glyphs whose masks the rasterizer has, and the pixels of these masks: it forgets
    /// all when they are too many.
    masks: HashSet<Shape>,
    mask_pixels: f64,
    /// The tile that the rasterizer has: its content, and where it is in the tile.
    tile: Option<(*const SvgDrawItem, Matrix)>,
    /// The work that is left.
    left: f64,
    depth: usize,
}

/// The space that items are in.
#[derive(Clone, Copy)]
struct Space {
    /// To the pixels of the target.
    matrix: Matrix,
    /// False for a space with a perspective, whose items may cover all of the target.
    is_affine: bool,
}

impl Space {
    /// The space inside a group with `transform`.
    fn inside(self, transform: &GroupTransform) -> Space {
        let GroupTransform::Matrix(m) = transform else {
            return self;
        };
        let matrix = self.matrix.multiply(m);
        if self.is_affine && m.is_affine() && matrix.is_finite() {
            return Space {
                matrix,
                is_affine: true,
            };
        }
        Space {
            is_affine: false,
            ..self
        }
    }

    /// The pixels of `bounds` in `area`.
    fn covered(self, bounds: Rect, area: Rect) -> f64 {
        if !self.is_affine {
            return pixels(area);
        }
        let bounds = self.matrix.map_rect(&bounds);
        bounds.intersection(&area).map_or(0.0, pixels)
    }

    /// How many times as large an area becomes.
    fn growth(self) -> f64 {
        let Matrix { a, b, c, d, .. } = self.matrix;
        (f64::from(a) * f64::from(d) - f64::from(b) * f64::from(c)).abs()
    }
}

impl Count<'_> {
    /// Takes `work` from what is left; false if it is not enough, also for a work that is
    /// not a number.
    fn take(&mut self, work: f64) -> bool {
        self.left -= work;
        self.left >= 0.0
    }

    /// Takes the work of drawing `items`, which `matrix` maps to the pixels of a target that
    /// shows `area`; false if it is too much.
    fn items(&mut self, items: &[DisplayItem], area: Rect, matrix: Matrix) -> bool {
        let outer = Space {
            matrix,
            is_affine: true,
        };
        let mut groups = vec![outer];
        for item in items {
            let space = groups.last().copied().unwrap_or(outer);
            let fits = match item {
                DisplayItem::PushTransform { transform, .. } => {
                    groups.push(space.inside(transform));
                    self.take(PATH)
                }
                DisplayItem::PopTransform => {
                    groups.pop();
                    true
                }
                _ => self.item(item, area, space),
            };
            if !fits {
                return false;
            }
        }
        true
    }

    fn item(&mut self, item: &DisplayItem, area: Rect, space: Space) -> bool {
        let covered = |bounds: Rect| space.covered(bounds, area);
        match item {
            DisplayItem::HitShape { .. } => self.take(0.0),
            DisplayItem::PushFilter { filter, bounds, .. } => {
                // (The layer also has what the filter moves into the target.)
                let growth = space.growth();
                let reach = f64::from(filter::list_reach(filter, 1.0)) * growth.sqrt().max(1.0);
                let layer = pixels(filter::css_output(*bounds, filter)) * growth;
                let pixels = layer.min(pixels(area.outset(reach as f32)));
                self.take(PATH + pixels * passes(filter) * FILTER_PASS)
            }
            DisplayItem::BackdropFilter { rect, filter, .. } => {
                self.take(PATH + covered(*rect) * passes(filter) * FILTER_PASS)
            }
            DisplayItem::PushOpacity { bounds, .. } => self.take(PATH + covered(*bounds) * BLEND),
            DisplayItem::PushSvgClip {
                clip,
                transform,
                bounds,
                ..
            } => {
                self.take(PATH + covered(*bounds) * BLEND)
                    && self.clip(clip, area, &space.matrix.multiply(transform), 0)
            }
            DisplayItem::PushMask { bounds, layers } => {
                let each = covered(*bounds) * BLEND;
                self.take(PATH + each * (1.0 + layers.len() as f64))
                    && layers.iter().all(|layer| match &layer.image {
                        MaskLayerImage::Content { items, .. } => {
                            self.nested(|count| count.items(items, area, space.matrix))
                        }
                        _ => true,
                    })
            }
            DisplayItem::Rect { rect, color, .. } => {
                let each = if color.a == 255 { 1.0 } else { BLEND };
                self.take(PATH + covered(*rect) * each)
            }
            DisplayItem::FillPath { paint, .. } | DisplayItem::StrokePath { paint, .. } => {
                let (work, pixels) = outline_work(item, &space.matrix, area, self.left);
                let each = match paint {
                    DrawPaint::Color(color) if color.a == 255 => 1.0,
                    _ => BLEND * pixel_work(paint),
                };
                self.take(work + pixels * each) && self.tile(item, &space.matrix)
            }
            DisplayItem::SvgText(text) => self.text(text, area, space),
            DisplayItem::Text {
                origin,
                font,
                size,
                glyphs,
                ..
            } => {
                let at = Matrix::translate(origin.x, origin.y);
                let run = (*font, *size, &**glyphs, 0.0);
                self.run(run, area, space, &at)
            }
            other => self.take(PATH + other.bounds().map_or(0.0, covered) * BLEND),
        }
    }

    /// `count` with a level of nesting more; false if they are too many.
    fn nested(&mut self, count: impl FnOnce(&mut Self) -> bool) -> bool {
        self.depth += 1;
        let fits = self.depth <= MAX_DEPTH && count(self);
        self.depth -= 1;
        fits
    }

    /// The shapes of a clip, which `matrix` maps to pixels: each is drawn into a layer.
    fn clip(&mut self, clip: &ClipPath, area: Rect, matrix: &Matrix, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let region = |count: &mut Self, region: &ClipRegion, pixels: f64| {
            count.take(PATH + 2.0 * BLEND * pixels)
                && match region {
                    ClipRegion::Path(clip) => count.clip(clip, area, matrix, depth + 1),
                    ClipRegion::Rect(_) => true,
                }
        };
        for shape in &clip.shapes {
            let device = matrix.multiply(&shape.transform);
            let bounds = path_bounds(&shape.path, &device, 0.0);
            let shown = bounds.intersection(&area).map_or(0.0, pixels);
            // (Edges of clips are few; the rasterizer counts what they cross.)
            let work = PATH + outline_charge(shape.path.segments().len()) + shown * BLEND;
            if !self.take(work) || !shape.clip.iter().all(|inner| region(self, inner, shown)) {
                return false;
            }
        }
        clip.outer
            .iter()
            .all(|outer| region(self, outer, pixels(area)))
    }

    /// The tile of the pattern that `item` paints with, which `matrix` maps to pixels.
    fn tile(&mut self, item: &DisplayItem, matrix: &Matrix) -> bool {
        let (DisplayItem::FillPath {
            paint, transform, ..
        }
        | DisplayItem::StrokePath {
            paint, transform, ..
        }) = item
        else {
            return true;
        };
        let DrawPaint::Pattern(pattern) = paint else {
            return true;
        };
        let PatternPaint { items, .. } = &**pattern;
        let Some(((width, height), content)) = pattern_tile(pattern, &matrix.multiply(transform))
        else {
            return true;
        };
        if self.tile == Some((items.as_ptr(), content)) {
            return true;
        }
        self.tile = Some((items.as_ptr(), content));
        let area = Rect::new(0.0, 0.0, width as f32, height as f32);
        // The items are converted here and for the drawing.
        self.take(2.0 * PATH * items.len() as f64 + BLEND * pixels(area))
            && self.nested(|count| {
                let items = inline_svg::items(items.iter().cloned(), &content);
                count.items(&items, area, Matrix::IDENTITY)
            })
    }

    fn text(&mut self, text: &Arc<SvgText>, area: Rect, space: Space) -> bool {
        let stroke = text.stroke.map_or(0.0, |(width, _)| width);
        let run = (text.font, text.size, &*text.glyphs, stroke);
        self.run(run, area, space, &text.transform)
    }

    /// The glyphs of a font at a size with a stroke (0: a fill), which `transform` puts into
    /// `space`.
    fn run(
        &mut self,
        (font, size, glyphs, stroke): (FontId, f32, &[PositionedGlyph], f32),
        area: Rect,
        space: Space,
        transform: &Matrix,
    ) -> bool {
        let m = space.matrix.multiply(transform);
        // Corners reach over the outline by up to two widths of the stroke.
        let stretch = m.a.hypot(m.b).max(m.c.hypot(m.d));
        let around = 4.0 * stroke * stretch + 2.0;
        // The farthest that the rasterizer looks for glyphs that reach into the target.
        let near = area.outset(5.0 * (size + stroke) * stretch + 2.0);
        let most = pixels(area);
        let look = [m.a * size, m.b * size, m.c * size, m.d * size, stroke].map(f32::to_bits);
        // The baseline of level and of upright text is on a whole pixel.
        let is_zero = |v: f32| v.abs() <= stretch * 1e-5;
        let (level, upright) = (is_zero(m.b) && is_zero(m.c), is_zero(m.a) && is_zero(m.d));
        for glyph in glyphs {
            let at = m.apply(Point::new(glyph.x, glyph.y));
            let hidden = at.x < near.x || at.x > near.right() || at.y < near.y;
            if space.is_affine && (hidden || at.y > near.bottom()) {
                continue;
            }
            let outline = self.glyph(font, glyph.id);
            let (width, height) = (outline.width * size, outline.height * size);
            let across = (m.a * width).abs() + (m.c * height).abs() + around;
            let down = (m.b * width).abs() + (m.d * height).abs() + around;
            let mask = f64::from(across) * f64::from(down);
            let part = |is_whole: bool, v: f32| if is_whole { 0 } else { subpixel_position(v).1 };
            let place = [part(upright, at.x), part(level, at.y)];
            let made = if self.has_mask((font, glyph.id, look, place), mask) {
                0.0
            } else {
                let side = mask.sqrt() * (MASK_SIDE + MASK_SIDE_SEGMENT * outline.segments);
                let passes = if stroke > 0.0 { STROKE_MASK } else { 1.0 };
                (MASK_SEGMENT * outline.segments + side) * passes + MASK_PIXEL * mask
            };
            if !self.take(made + BLEND * mask.min(most)) {
                return false;
            }
        }
        true
    }

    /// True if the rasterizer has the mask of `shape` with `pixels` pixels. If not, it makes
    /// it, and keeps it if it is not too large (`mask_cache.rs` of `swb-text`).
    fn has_mask(&mut self, shape: Shape, pixels: f64) -> bool {
        if self.masks.contains(&shape) {
            return true;
        }
        if pixels <= MAX_CACHED_MASK_PIXELS as f64 {
            let is_full = self.mask_pixels + pixels > MASK_CACHE_BUDGET as f64;
            if is_full || self.masks.len() >= MAX_CACHED_MASKS {
                self.masks.clear();
                self.mask_pixels = 0.0;
            }
            self.masks.insert(shape);
            self.mask_pixels += pixels;
        }
        false
    }

    fn glyph(&mut self, font: FontId, glyph: GlyphId) -> Outline {
        let fonts = self.fonts;
        *self.glyphs.entry((font, glyph)).or_insert_with(|| {
            let outline = fonts.glyph_outline(font, glyph, MEASURED_SIZE);
            let segments = outline.as_ref().map_or(0, Vec::len) as f64;
            let (width, height) = match outline.as_deref().and_then(extent) {
                Some((width, height)) => (width / MEASURED_SIZE, height / MEASURED_SIZE),
                // A picture is a square of the font size, about.
                None if fonts.has_pictures(font) => (1.25, 1.25),
                None => (0.0, 0.0),
            };
            Outline {
                width,
                height,
                segments,
            }
        })
    }
}

/// The width and the height of the box of the points of an outline.
fn extent(outline: &[OutlineSegment]) -> Option<(f32, f32)> {
    let mut found: Option<[f32; 4]> = None;
    let mut add = |x: f32, y: f32| {
        let [l, t, r, b] = found.unwrap_or([x, y, x, y]);
        found = Some([l.min(x), t.min(y), r.max(x), b.max(y)]);
    };
    for segment in outline {
        match *segment {
            OutlineSegment::MoveTo(x, y) | OutlineSegment::LineTo(x, y) => add(x, y),
            OutlineSegment::QuadTo(x1, y1, x, y) => {
                add(x1, y1);
                add(x, y);
            }
            OutlineSegment::CubicTo(x1, y1, x2, y2, x, y) => {
                add(x1, y1);
                add(x2, y2);
                add(x, y);
            }
            OutlineSegment::Close => {}
        }
    }
    found.map(|[l, t, r, b]| (r - l, b - t))
}

fn pixels(rect: Rect) -> f64 {
    f64::from(rect.width.max(0.0)) * f64::from(rect.height.max(0.0))
}

/// The color passes of a filter for each pixel.
fn passes(filter: &[swb_style::FilterFunction]) -> f64 {
    filter::list_work(filter) as f64
}
