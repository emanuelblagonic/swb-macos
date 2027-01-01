//! CPU rasterization of a display list with tiny-skia.
//!
//! Coordinates in the display list are CSS px relative to the document.
//! The rasterizer converts them to device px of the target (it subtracts
//! the scroll offset and multiplies by the device scale factor) and draws
//! in device px.
//!
//! - Rectangles without rounded corners, clips and the edges of borders
//!   without rounded corners are snapped to device pixels and filled
//!   without anti-aliasing, so that adjacent boxes have no seams.
//! - An opacity group draws into a layer that covers only the visible part
//!   of the group's bounds; the layer is then composited with the group
//!   opacity. A mask group does the same; before it is composited, the
//!   layer is multiplied by the mask, whose layers are rendered into
//!   layers of the same size (`crate::mask`). Group layers have a memory
//!   budget and masks a work budget.
//! - A filter group (`raster/filter_layer.rs`, `crate::filter`) draws into a
//!   layer without the enclosing clips and changes its pixels when it ends
//!   (color functions, blur, drop shadow); the clips apply when the result
//!   is composited. A filter work budget bounds the steps.
//! - Gradients (`raster/gradient.rs`) are interpolated in premultiplied
//!   space: tiny-skia interpolates colors without the alpha, so
//!   `premultiplied_stops` cuts the pairs of stops that need it into
//!   sections.
//! - A tall target (a full-page screenshot) can be rasterized in strips
//!   ([`rasterize_in_strips`]); the budgets apply to each strip.
//! - Parts of a target can be rasterized alone ([`rasterize_region`], ADR
//!   0044 section 18), with the pixels of a full raster: every pixmap keeps
//!   its full-raster size and place, and only the items are culled and the
//!   drawing that is the same for each pixel is limited (the `region` of
//!   the rasterizer, `raster/region.rs`).
//! - Glyphs come from the `text` crate as alpha masks and are blended by
//!   [`blit_mask`].
//! - Vector (SVG) images are rendered at the device pixel size of one tile
//!   and then drawn like raster images. Large raster images are drawn from
//!   reduced levels (`crate::reduce`) within a work budget per frame. A
//!   single image drawn 1:1 or with bilinear scaling, with opacity 1 (over
//!   the surface, or in place of its pixels for an opaque video frame), into
//!   whole pixels takes a fast path with the general path's bytes
//!   (`raster/image_fast.rs`, M23 step 8c). The fast paths and the composite
//!   of a layer divide a large draw by rows among up to 6 threads (8 on macOS)
//!   (`raster/parallel.rs`, M25 step 5): the same bytes.
//! - Inline SVG (ADR 0023) draws path items (fills and strokes, in
//!   `raster/path.rs`) with tiny-skia, directly in every frame. Each path
//!   is charged an estimate of its work (`crate::path_cost`) against the
//!   path work budget of the strip ([`path::MAX_PATH_WORK`]) and is not
//!   drawn if it does not fit; a stroke with too many dashes is drawn
//!   solid.
//! - An SVG clip group (`raster/svg_clip.rs`, ADR 0023 and ADR 0024) draws
//!   into a layer that is multiplied by the coverage of its clip path. A
//!   rounded overflow clip is such a group; when its layer or coverage
//!   does not fit into the budgets, it falls back to the rectangle clip
//!   instead of hiding its content.
//! - Transform groups that only translate (fixed and sticky boxes,
//!   `translate()`) move the coordinates of their items, so they are
//!   exact. A group with another transform (rotation, scale, skew) is
//!   drawn into a layer in its own coordinates, at the device resolution
//!   times the largest scale factor of the transform, and the layer is
//!   then drawn with the transform and bilinear filtering (ADR 0016). The
//!   layer covers only the part of the group that can be visible in the
//!   strip, has at most [`MAX_TRANSFORM_LAYER_PIXELS`] pixels and sides of
//!   at most [`MAX_TRANSFORM_LAYER_SIDE`] pixels (a larger layer gets a
//!   lower resolution). Such layers nest at most [`MAX_TRANSFORM_DEPTH`]
//!   deep. A transform layer is an open layer for the memory budget of
//!   group layers while it is drawn, and the layers of one strip have a
//!   work budget ([`MAX_TRANSFORM_PIXELS`]); groups beyond these limits
//!   are not drawn.
//! - A frame (`raster/frame.rs`, ADR 0031 section 4) draws the display list
//!   of its document in place, inside the groups that are open at its item:
//!   the budgets of the strip cover it. [`frame::MAX_FRAME_ITEMS`] bounds
//!   the items of the frames of a strip.

use std::rc::Rc;
use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::{GroupTransform, Matrix, Point, Rect, StickyCache, has_rounded_corner};
use swb_style::{MixBlendMode, Rgba};
use swb_text::{Glyphs, MaskStyle, StrokeJoin};
use tiny_skia::{
    FillRule, FilterQuality, IntSize, Mask, Paint, Path, PathBuilder, Pattern, Pixmap, PixmapMut,
    PixmapPaint, SpreadMode, Stroke, Transform,
};

use crate::display_list::{DisplayItem, ImageRef, Radii, SvgText};
use crate::image::{DecodedImage, ImageKind};
use crate::mask::{self, MaskLayer, MaskLayerImage};
use crate::reduce::Reductions;
#[cfg(test)]
use crate::svg::MAX_RENDER_PIXELS;
use crate::svg::{FrameBudget, VectorCache};

mod backdrop;
mod bands;
pub(crate) mod blend;
mod border;
mod border_image;
mod cache;
mod composite;
mod composited;
mod conic;
mod coverage;
mod cull;
mod far;
mod filter_cache;
mod filter_layer;
mod frame;
mod geometry;
mod gradient;
mod gradient_layer;
mod image_fast;
mod layers;
mod linear;
mod masks;
mod parallel;
mod path;
mod radial;
mod ramp;
mod region;
mod shaded;
mod share;
mod strips;
mod svg_clip;
mod svg_paint;
mod transform_layer;

#[cfg(test)]
pub(crate) use bands::TEST_ROWS;
use blend::blend_mode;
pub(crate) use border::draws_rings;
pub use cache::{CacheStats, RasterCache};
use composited::Composited;
pub(crate) use composited::{group_layer_scale, own_opacity};
#[doc(hidden)]
pub use cull::{CullCounts, cull_counts};
pub use frame::FrameContent;
use geometry::{
    AlphaMask, blit_mask, clip_mask, push_rounded_rect, shade, skia_rect, solid_paint,
    to_skia_color,
};
pub(crate) use geometry::{
    is_tiled, render_size, round_half_up, rounded_rect_path, scale_radii, snap, snap_by_size,
    snap_out, subpixel_position, vector_render_size,
};
use gradient::GradientRef;
pub(crate) use gradient::{gradient_line, is_shaded};

#[cfg(test)]
use gradient_layer::TilePlan;
use image_fast::FastImage;
use layers::{Budget, Layer, LayerKind, NewLayer, Skipped, SvgClipLayer};
#[cfg(test)]
pub(crate) use parallel::TEST_BANDS;
pub(crate) use path::outline_work;
use region::Region;
use share::Share;
pub(crate) use strips::rasterize_part;
pub use strips::{rasterize, rasterize_frame, rasterize_in_strips, rasterize_region};
use svg_clip::ClipResult;
pub(crate) use svg_paint::{pattern_tile, pixel_work};
use transform_layer::GroupItems;

/// The parts of a device px that the coordinates of a part of a layer have. A
/// layer of 8192 px keeps them in an `f32`; the coordinates of a longer one have
/// fewer anyway.
const GRID: f32 = 1024.0;

/// How far (device px) a drawing can reach beyond the area that it gives
/// for culling: a raster of parts draws what reaches this close to a part.
/// A border of a box narrower than its border widths snaps its inner edge
/// to at least one pixel, which can lie one pixel outside the outer edge
/// (backlog); other areas are exact.
const REGION_SLACK: f32 = 2.0;

/// The rows (device px) of a band of the page in which a linear gradient
/// starts the coordinates of its pixels (ADR 0075): at two scroll offsets
/// of whole device px it gives the same pixels, except in the band that the
/// top of the viewport cuts.
pub(crate) const SHADER_BAND: f32 = 256.0;

/// The most pixels of a layer for a transform group (a larger layer gets
/// a lower resolution).
const MAX_TRANSFORM_LAYER_PIXELS: f32 = 4096.0 * 1024.0;

/// The longest side of a layer for a transform group, in pixels.
const MAX_TRANSFORM_LAYER_SIDE: f32 = 16_384.0;

/// The work of the layers of transform groups in one strip (see
/// [`rasterize_in_strips`]), in pixels: 64 Mpx, or eight times the strip's
/// pixels if that is more. A layer costs its pixels (drawing its content)
/// and the device pixels that it covers (drawing it with filtering). A
/// group whose layer does not fit into the rest of the budget is not
/// drawn.
const MAX_TRANSFORM_PIXELS: u64 = 64 * 1024 * 1024;

/// The deepest nesting of layers for transform groups.
const MAX_TRANSFORM_DEPTH: usize = 8;

/// Supplies the resources of a document to the rasterizer: its decoded
/// images and the content of its frames.
///
/// The threads of a raster share it.
pub trait ImageSource: Sync {
    /// The decoded image, if it is loaded.
    fn image(&self, image: &ImageRef) -> Option<&DecodedImage>;

    /// The cache for vector images rendered at their drawn size. Without a
    /// cache, vector images are rendered for every draw.
    fn vector_cache(&self) -> Option<&VectorCache>;

    /// The content of the frame of the `iframe` element `node`, if it has
    /// one to draw. The default has no frames.
    fn frame(&self, _node: NodeId) -> Option<FrameContent<'_>> {
        None
    }

    /// The content generation of `image` (0 by default): a source whose
    /// image changes its pixels without a new display list (a video frame,
    /// M14) gives a new number, so that the damage of the next frame
    /// covers the image (`crate::damage`).
    fn generation(&self, _image: &ImageRef) -> u64 {
        0
    }

    /// True if the pixels of `image` can change often without a new display list: a video or a
    /// canvas. It gets a layer of its own (`crate::scene`). Default: no.
    fn is_live(&self, _image: &ImageRef) -> bool {
        false
    }

    /// Whether the rectangle of `image` snaps to whole pixels by rounding its
    /// origin and its size each (a video frame: Chromium draws the frame of
    /// a 320 x 240 video that `object-fit: contain` puts at 66.67 to 333.33
    /// into the pixels 67 to 333, 267 wide), not by rounding the edges (an
    /// image: 67 to 332, 266 wide). Default: no.
    fn rounds_size(&self, _image: &ImageRef) -> bool {
        false
    }

    /// The most work that SVG paths may take in each part of a raster (`raster/path.rs`), if
    /// it is not that of a page: for an image in the page.
    fn path_work(&self) -> Option<f64> {
        None
    }

    /// The cache of the pixels of earlier rasters of the document
    /// (`raster/cache.rs`, ADR 0044 section 19). Without one, everything is
    /// drawn in every raster. The default has none.
    fn raster_cache(&self) -> Option<&RasterCache> {
        None
    }
}

/// What a rasterization left out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterReport {
    /// A budget left something out or drew it coarser (an SVG image from a
    /// rendering of another size, a large image from a coarser level, a
    /// group or a path not drawn): a later raster of the same list can draw
    /// more, so a later frame must not keep these pixels (ADR 0044 section
    /// 18).
    pub incomplete: bool,
}

/// A rectangle of whole device pixels: columns `x..x + width`, rows
/// `y..y + height`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PixelRect {
    /// The first column.
    pub x: u32,
    /// The first row.
    pub y: u32,
    /// The number of columns.
    pub width: u32,
    /// The number of rows.
    pub height: u32,
}

impl PixelRect {
    /// The rectangle of columns `x0..x1` and rows `y0..y1` (empty if
    /// `x1 <= x0` or `y1 <= y0`).
    pub fn from_edges(x0: u32, y0: u32, x1: u32, y1: u32) -> PixelRect {
        PixelRect {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        }
    }

    /// The column after the last one.
    pub fn right(&self) -> u32 {
        self.x.saturating_add(self.width)
    }

    /// The row after the last one.
    pub fn bottom(&self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// True if it has no pixel.
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// The number of pixels.
    pub fn area(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// The part inside a target of `width` x `height` pixels.
    #[must_use]
    pub fn clamp_to(&self, width: u32, height: u32) -> PixelRect {
        PixelRect::from_edges(
            self.x.min(width),
            self.y.min(height),
            self.right().min(width),
            self.bottom().min(height),
        )
    }

    /// The rectangle as a [`Rect`] of device px.
    pub(crate) fn to_rect(self) -> Rect {
        Rect::new(
            self.x as f32,
            self.y as f32,
            self.width as f32,
            self.height as f32,
        )
    }
}

/// Where and how to rasterize.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterParams {
    /// The scroll offset in CSS px: this document point maps to the target's
    /// top-left corner.
    pub scroll: Point,
    /// The scroll offset of the viewport that fixed and sticky boxes are
    /// placed for: `scroll` for a viewport; a full-page screenshot draws
    /// the page from its top (`scroll` 0) with them where they are at the
    /// page's scroll offset (as Chromium).
    pub viewport_scroll: Point,
    /// Device pixels per CSS px.
    pub scale: f32,
}

impl RasterParams {
    /// The scroll offset in whole device px, if it is whole on both axes:
    /// the engine snaps the offsets of the viewport to whole device px
    /// (ADR 0063), and their product with the scale is whole up to the
    /// error of `f32`. `None` for other offsets.
    ///
    /// With whole offsets the rasterizer multiplies list coordinates by the
    /// scale first and subtracts the offset last (ADR 0075): two rasters
    /// whose offsets differ by whole device px then place an item at device
    /// coordinates that differ by exactly that number of px.
    pub fn whole_device_scroll(&self) -> Option<Point> {
        let whole = |v: f32| {
            let device = f64::from(v) * f64::from(self.scale);
            let rounded = device.round();
            // Far above the error of an offset of whole device px in `f32`
            // (a relative 2^-23), far below a pixel.
            let tolerance = (rounded.abs() * 1e-6).max(1e-3);
            ((device - rounded).abs() <= tolerance && rounded.abs() < 1e7).then_some(rounded as f32)
        };
        Some(Point::new(whole(self.scroll.x)?, whole(self.scroll.y)?))
    }
}

/// The most pixels that the layers of open opacity, mask and transform
/// groups may hold together in one strip (see [`rasterize_in_strips`]): 64
/// Mpx (256 MiB), or four times the strip if that is more, so that a mask
/// group, the temporary layer of its mask and two enclosing groups always
/// fit. An opacity or mask layer is at most as large as the strip, a
/// transform layer at most [`MAX_TRANSFORM_LAYER_PIXELS`]. When a layer
/// does not fit, an opacity group draws its content directly (without the
/// opacity) and a mask or transform group draws nothing, so that deeply
/// nested groups cannot exhaust memory. While a mask is applied, its
/// coverage buffers take 2 more bytes per pixel of the group.
const MAX_GROUP_LAYER_PIXELS: u64 = 64 * 1024 * 1024;

/// The mask work of one strip, in pixels: 64 Mpx, about 0.4 s (measured:
/// about 6.4 ns per pixel), or four times the strip's pixels and two row
/// costs per row if that is more. A mask group starts only if all its
/// work fits into the rest of the budget: for each mask layer, the
/// group's layer pixels, its rows (see [`ROW_COST_PIXELS`]), and the
/// gradient tiles that it draws or renders (see [`Rasterizer::mask_work`]).
/// So a strip-sized group with up to four mask layers (images, or
/// gradients that are not repeated) renders when it is the strip's first
/// mask group. A group
/// that does not fit gets no layer and draws nothing, so that many large
/// masks with many layers cannot hang the engine. Nothing is charged
/// after a group starts, so a strip never does more mask work than the
/// budget. Wikipedia's icons need about 0.02 Mpx.
const MAX_MASK_PIXELS: u64 = 64 * 1024 * 1024;

/// The filter work of one strip, in pixels of one color pass (see
/// `crate::filter::work`): 128 Mpx, about 0.3 s (a blur counts six passes), or
/// eight times the strip's pixels if that is more. A filter group starts
/// only if its work fits into the rest of the budget; a group that does not
/// fit draws its content without the filter.
const MAX_FILTER_PIXELS: u64 = 128 * 1024 * 1024;

/// The work of one row in pixels, for the mask budget. Drawing a row has a
/// fixed cost: a 1 px wide tile takes about 82 ns per pixel instead of
/// 6.4 ns (measured).
const ROW_COST_PIXELS: u64 = 16;

/// The bytes of the masks of glyphs that one text has at the same time, about.
const MASK_BYTES_AT_ONCE: f32 = 16.0 * 1024.0 * 1024.0;

/// A `-webkit-text-stroke-width` (CSS px) from which no stroke paints, only
/// the fill: Chromium 148 draws the stroke up to 8100 px (the ink of a
/// 30 px "Hi" grows with the width) and not at 8191 px (probe
/// `text-stroke-limit`).
const MAX_STROKE_WIDTH: f32 = 8191.0;

/// The used width of a stroke of `width` CSS px on text of `size` px, or
/// `None` if no stroke paints (from `MAX_STROKE_WIDTH` on).
///
/// The widest stroke that is drawn is twice the font size, at least 16 px.
/// A wider stroke costs a mask of (size + width)^2 pixels for each glyph;
/// the work of a page of 5,000 words with a stroke of 1,000 px was 10 s.
/// Strokes of up to twice the font size are unchanged; wider ones are
/// narrower than in Chromium (a blob that grows with the width).
pub(crate) fn used_stroke_width(size: f32, width: f32) -> Option<f32> {
    if width >= MAX_STROKE_WIDTH {
        return None;
    }
    Some(width.min((2.0 * size).max(16.0)))
}

struct Rasterizer<'a> {
    /// The pixels of the target (or of a strip of it), premultiplied RGBA.
    target: &'a mut [u8],
    /// The width and height of `target`.
    target_size: (u32, u32),
    /// The device px of the target's first pixel (whole numbers): of a strip
    /// in the whole target, or of a part of a layer (`crate::scene`).
    /// Subtracted after scaling, so that rounding is as in one pass.
    origin: Point,
    /// True for a part of a layer: device coordinates are rounded to
    /// [`GRID`]ths of a px before `origin` is subtracted. The parts of a layer
    /// have different origins, and a box must snap to the same px in all of them.
    on_grid: bool,
    params: RasterParams,
    /// `params.whole_device_scroll()`, computed once (see
    /// [`Rasterizer::device_offset`]).
    whole_scroll: Option<Point>,
    /// Open opacity and mask groups, innermost last.
    layers: Vec<Layer>,
    /// The budgets of the strip.
    budget: Budget,
    /// Clip rectangles in target device px, snapped to pixels; each entry
    /// is already intersected with the previous one.
    clips: Vec<Rect>,
    /// The mask of the innermost clip for the current surface, created on
    /// demand.
    mask: Option<Mask>,
    /// The rendering budget of this frame for SVG images.
    vectors: &'a mut FrameBudget,
    /// What the bands of the raster share; `None` in a raster of one band.
    share: Option<&'a Share>,
    /// The translation of the enclosing transform groups, in CSS px.
    translation: Point,
    /// The area that can be visible, in CSS px, in the coordinates that
    /// `params` maps to device px (before `translation`).
    visible: Rect,
    /// The pixels that matter, in target device px, in a raster of parts
    /// ([`rasterize_region`]): drawing elsewhere is wasted, and the drawing
    /// whose pixels do not depend on its extent is limited to it. `None`:
    /// every pixel matters.
    region: Option<Region>,
    /// The scroll offset of the viewport (the offset of fixed and sticky
    /// boxes depends on it); inside a layer, `params.scroll` is the origin
    /// of the layer instead. Inside a frame: the frame's viewport.
    viewport_scroll: Point,
    /// Where the top-left corner of the viewport is, in the coordinates
    /// that `params` maps to device px: content fixed to the viewport is
    /// drawn from here, whatever the enclosing translations are.
    /// `viewport_scroll` for the page, the corner of the frame's content
    /// box inside a frame.
    fixed_origin: Point,
    /// The clip of the viewport of the enclosing frame (target device px,
    /// inside the clips around the frame): content fixed to the viewport
    /// does not leave it. `None` outside frames (the target is the viewport).
    viewport_clip: Option<Rect>,
    /// The number of enclosing layers of transform groups.
    depth: usize,
    /// The nesting of frames and of the groups in them.
    frames: FrameNesting,
    /// The offsets of sticky boxes at `viewport_scroll`, shared by the
    /// groups of the strip (the rasterizer of a transform layer takes it
    /// over while it draws).
    sticky: StickyCache,
    /// The operator and opacity that [`Rasterizer::image`] draws with while
    /// a blend group of one image draws directly (see
    /// [`Rasterizer::blend_image_group`]); `None` otherwise.
    image_blend: Option<(tiny_skia::BlendMode, f32)>,
    /// True while an image with `image-rendering: pixelated` (or
    /// `crisp-edges`) draws: [`Rasterizer::image`] samples the nearest
    /// pixel and uses no reduced level.
    nearest_images: bool,
    /// The tile of the last pattern that a path was painted with.
    tile: Option<Rc<svg_paint::Tile>>,
}

/// The nesting of frames at a point of the drawing: all the rasterizers of
/// a strip share it.
#[derive(Clone, Copy, Default)]
struct FrameNesting {
    /// The number of enclosing frames.
    frames: u32,
    /// The number of enclosing transform groups inside frames (each adds
    /// to the stack of the rasterizer).
    groups: u32,
}

/// The pixels that drawing goes to: those of the innermost layer that does
/// not draw directly (which then counts as drawn), else the target of
/// `size`. `None` if that layer has no pixels.
fn top_pixmap<'t>(
    layers: &'t mut [Layer],
    target: &'t mut [u8],
    size: (u32, u32),
) -> Option<PixmapMut<'t>> {
    match layers.iter_mut().rev().find(|l| !l.direct) {
        None => PixmapMut::from_bytes(target, size.0, size.1),
        Some(layer) => {
            layer.drawn = true;
            layer.pixmap.as_mut().map(Pixmap::as_mut)
        }
    }
}

impl Rasterizer<'_> {
    /// Draws `items[range]`. `ends` comes from [`transform_ends`].
    fn run(
        &mut self,
        items: &[DisplayItem],
        range: std::ops::Range<usize>,
        ends: &[usize],
        fonts: &Glyphs<'_>,
        images: &dyn ImageSource,
    ) {
        let open = (self.layers.len(), self.clips.len());
        let mut i = range.start;
        while i < range.end {
            if self.stopped() {
                self.layers.truncate(open.0);
                self.clips.truncate(open.1);
                self.mask = None;
                break;
            }
            let Some(item) = items.get(i) else {
                break;
            };
            if let DisplayItem::PushTransform {
                transform,
                bounds,
                fixed_bounds,
                composited,
                ..
            } = item
            {
                let end = ends.get(i).copied().unwrap_or(range.end).min(range.end);
                let group = || GroupItems {
                    items,
                    range: i + 1..end,
                    ends,
                };
                let outer = Matrix::translate(self.translation.x, self.translation.y);
                let m = match transform {
                    GroupTransform::Fixed => {
                        Matrix::translate(self.fixed_origin.x, self.fixed_origin.y)
                    }
                    other => other.resolve_with(&outer, self.viewport_scroll, &mut self.sticky),
                };
                // Content fixed to the viewport in the group moves with the
                // viewport scroll offset.
                let fixed_visible =
                    fixed_bounds.is_some_and(|f| self.can_show(&f.translate(self.fixed_origin)));
                let visible =
                    m.is_finite() && (self.can_show(&m.map_visible(bounds)) || fixed_visible);
                if visible && self.enter_group() {
                    if m.is_translation() {
                        let saved = self.translation;
                        self.translation = Point::new(m.e, m.f);
                        self.run(items, i + 1..end, ends, fonts, images);
                        self.translation = saved;
                    } else if !*composited
                        || fixed_bounds.is_some()
                        || matches!(
                            self.composited_layer(group(), &m, *bounds, fonts, images),
                            Composited::Fallback
                        )
                    {
                        self.transform_layer(group(), &m, *bounds, fonts, images);
                    }
                    self.leave_group();
                }
                i = end + 1;
                continue;
            }
            if let Some(next) = self.blend_image_group(items, i..range.end, (images, fonts)) {
                i = next;
                continue;
            }
            let bounds = item.bounds().map(|b| b.translate(self.translation));
            if bounds.is_none_or(|b| self.can_show(&b)) {
                self.item(item, fonts, images);
            } else if self.region.is_some()
                && matches!(
                    item,
                    DisplayItem::FillPath { .. } | DisplayItem::StrokePath { .. }
                )
                && bounds.is_some_and(|b| b.intersection(&self.visible).is_some())
            {
                // In the box around the parts, but in no part.
                cull::count_culled();
            }
            i += 1;
        }
    }

    /// Tells the other bands of the raster what this one charged to its budgets
    /// since the last call. True if the bands stop ([`Share`]): then their
    /// pixels are not used, and what is being made is not complete.
    fn stopped(&mut self) -> bool {
        let Some(share) = self.share else {
            return false;
        };
        let work = self.budget.work();
        if work != self.budget.told {
            share.charge(&self.budget.told, &work, &self.budget.most_of_bands());
            self.budget.told = work;
        }
        let stopped = share.stopped();
        self.budget.skipped.layers |= stopped;
        stopped
    }

    /// True if a drawing in `area` (CSS px, the coordinates that `params`
    /// maps to device px) can change a pixel that matters: it is in the
    /// visible area, and in a raster of parts it touches one of them.
    fn can_show(&self, area: &Rect) -> bool {
        area.intersection(&self.visible).is_some()
            && self.region.as_ref().is_none_or(|region| {
                let s = self.params.scale;
                let origin = self.list_point_to_device(area.origin());
                let device = Rect::new(origin.x, origin.y, area.width * s, area.height * s);
                region.touches(&device.outset(REGION_SLACK + 1.0))
            })
    }

    #[allow(clippy::too_many_lines)] // One arm per item.
    fn item(&mut self, item: &DisplayItem, fonts: &Glyphs<'_>, images: &dyn ImageSource) {
        match item {
            DisplayItem::Rect { rect, radii, color } => self.fill_rect(*rect, radii, *color),
            DisplayItem::Border {
                rect,
                widths,
                colors,
                styles,
                radii,
            } => self.border(*rect, *widths, *colors, *styles, radii),
            DisplayItem::Text {
                origin,
                font,
                size,
                glyphs,
                color,
                smoothing,
            } => self.text(
                *origin,
                (*font, *size, *smoothing),
                glyphs,
                (*color, None),
                fonts,
            ),
            DisplayItem::TextStroke {
                origin,
                font,
                size,
                glyphs,
                width,
                color,
                smoothing,
            } => self.text(
                *origin,
                (*font, *size, *smoothing),
                glyphs,
                (*color, Some(*width)),
                fonts,
            ),
            DisplayItem::SvgText(text) => self.svg_text(text, fonts),
            DisplayItem::Image {
                image,
                rect,
                tile,
                clip,
                pixelated,
                snapped,
            } => {
                if let Some(decoded) = images.image(image) {
                    self.nearest_images = *pixelated;
                    self.decoded_image(
                        decoded,
                        (images.vector_cache(), fonts),
                        (*rect, *tile, *clip),
                        Edges::of(*snapped, images.rounds_size(image)),
                    );
                    self.nearest_images = false;
                }
            }
            DisplayItem::BorderImage {
                image,
                pixelated,
                current_color,
            } => self.border_image(image, *pixelated, *current_color, (images, fonts)),
            DisplayItem::LinearGradient {
                rect,
                tile,
                clip,
                gradient,
                current_color,
            } => self.gradient_layer(
                *rect,
                *tile,
                *clip,
                GradientRef::Linear(gradient),
                *current_color,
            ),
            DisplayItem::RadialGradient {
                rect,
                tile,
                clip,
                gradient,
                current_color,
            } => self.gradient_layer(
                *rect,
                *tile,
                *clip,
                GradientRef::Radial(gradient),
                *current_color,
            ),
            DisplayItem::ConicGradient {
                rect,
                tile,
                clip,
                gradient,
                current_color,
            } => self.gradient_layer(
                *rect,
                *tile,
                *clip,
                GradientRef::Conic(gradient),
                *current_color,
            ),
            DisplayItem::PushClip(rect) => self.push_rect_clip(*rect),
            // The target is the viewport (or a strip of it): the clip
            // hides nothing there. In a frame it is the frame's viewport.
            DisplayItem::PushViewportClip => {
                let (width, height) = self.target_size;
                let clip = self
                    .viewport_clip
                    .unwrap_or_else(|| Rect::new(0.0, 0.0, width as f32, height as f32));
                self.clips.push(clip);
                self.mask = None;
            }
            DisplayItem::PopClip => {
                self.clips.pop();
                self.mask = None;
            }
            DisplayItem::PushOpacity {
                opacity,
                blend,
                bounds,
                fixed_bounds,
                escapes_clips,
            } => self.push_layer(NewLayer {
                opacity: *opacity,
                bounds: *bounds,
                fixed_bounds: *fixed_bounds,
                kind: match blend {
                    MixBlendMode::Normal => LayerKind::Opacity,
                    mode => LayerKind::Blend(*mode),
                },
                escapes_clips: *escapes_clips,
            }),
            DisplayItem::PushFilter {
                filter,
                current_color,
                bounds,
                fixed_bounds,
                escapes_clips,
            } => self.push_filter(
                filter,
                *current_color,
                *bounds,
                *fixed_bounds,
                *escapes_clips,
            ),
            // The mask is drawn inside the enclosing clips, so content
            // fixed to the viewport in the group cannot escape them.
            DisplayItem::PushMask { bounds, layers } => {
                let kind = LayerKind::Mask(Arc::clone(layers));
                self.push_layer(NewLayer::new(*bounds, kind));
            }
            DisplayItem::BackdropFilter { .. } => self.backdrop_item(item),
            DisplayItem::PopOpacity
            | DisplayItem::PopFilter
            | DisplayItem::PopMask
            | DisplayItem::PopSvgClip => {
                self.pop_layer(images, fonts);
            }
            DisplayItem::Polyline {
                points,
                width,
                color,
            } => self.polyline(points, *width, *color),
            DisplayItem::Polygon { points, color } => self.polygon(points, *color),
            DisplayItem::FillPath { .. }
            | DisplayItem::StrokePath { .. }
            | DisplayItem::PushSvgClip { .. } => self.svg_item(item, fonts, images),
            DisplayItem::Frame { node, rect, .. } => self.frame(*node, *rect, fonts, images),
            // `run` handles transform groups.
            DisplayItem::HitRegion { .. }
            | DisplayItem::HitShape { .. }
            | DisplayItem::PushTransform { .. }
            | DisplayItem::PopTransform => {}
        }
    }

    /// Strokes a line through `points` with butt caps and miter joins.
    fn polyline(&mut self, points: &[Point], width: f32, color: Rgba) {
        if color.is_transparent() || width <= 0.0 || points.len() < 2 {
            return;
        }
        let Some(path) = self.device_path(points, false) else {
            return;
        };
        let stroke = Stroke {
            width: width * self.params.scale,
            ..Stroke::default()
        };
        let bounds = path.bounds();
        let grow = stroke.width * 2.0;
        let device = Rect::new(
            bounds.x() - grow,
            bounds.y() - grow,
            bounds.width() + 2.0 * grow,
            bounds.height() + 2.0 * grow,
        );
        let paint = solid_paint(color, true);
        self.draw(device, |p, t, m| {
            p.stroke_path(&path, &paint, &stroke, t, m);
        });
    }

    /// Fills the polygon through `points` (non-zero winding rule).
    fn polygon(&mut self, points: &[Point], color: Rgba) {
        if color.is_transparent() || points.len() < 3 {
            return;
        }
        let Some(path) = self.device_path(points, true) else {
            return;
        };
        let bounds = path.bounds();
        let device = Rect::new(
            bounds.x() - 1.0,
            bounds.y() - 1.0,
            bounds.width() + 2.0,
            bounds.height() + 2.0,
        );
        let paint = solid_paint(color, true);
        self.draw(device, |p, t, m| {
            p.fill_path(&path, &paint, FillRule::Winding, t, m);
        });
    }

    /// The path through `points` in device coordinates, closed if
    /// `close`. `None` if it is empty or not finite.
    fn device_path(&self, points: &[Point], close: bool) -> Option<Path> {
        let mut pb = PathBuilder::new();
        for (i, p) in points.iter().enumerate() {
            let d = self.to_device_point(*p);
            if i == 0 {
                pb.move_to(d.x, d.y);
            } else {
                pb.line_to(d.x, d.y);
            }
        }
        if close {
            pb.close();
        }
        pb.finish()
    }

    // ----- Coordinates and surfaces -----

    fn to_device(&self, r: Rect) -> Rect {
        let p = self.to_device_point(r.origin());
        let s = self.params.scale;
        Rect::new(p.x, p.y, self.grid(r.width * s), self.grid(r.height * s))
    }

    /// `v` device px, on the grid of a part of a layer.
    fn grid(&self, v: f32) -> f32 {
        if self.on_grid {
            (v * GRID).round() / GRID
        } else {
            v
        }
    }

    fn to_device_point(&self, p: Point) -> Point {
        self.list_point_to_device(Point::new(
            p.x + self.translation.x,
            p.y + self.translation.y,
        ))
    }

    /// A point in the coordinates that `params` maps to device px (after
    /// `translation`) in target device px. With a scroll offset of whole
    /// device px (the page's raster), the offset comes last (ADR 0075):
    /// then the device coordinates of a point at two such offsets differ by
    /// exactly the difference of the offsets, where it is visible.
    fn list_point_to_device(&self, p: Point) -> Point {
        let s = self.params.scale;
        match self.device_offset() {
            Some(d) => Point::new(self.grid(p.x * s) - d.x, self.grid(p.y * s) - d.y),
            None => Point::new(
                self.grid((p.x - self.params.scroll.x) * s) - self.origin.x,
                self.grid((p.y - self.params.scroll.y) * s) - self.origin.y,
            ),
        }
    }

    /// The whole device px that [`Self::list_point_to_device`] subtracts
    /// after scaling: the scroll offset and the origin of the strip or part.
    /// `None` inside a transform layer, whose origin is not whole, and for an
    /// offset that is not whole.
    fn device_offset(&self) -> Option<Point> {
        if self.depth > 0 {
            return None;
        }
        let d = self.whole_scroll?;
        Some(Point::new(d.x + self.origin.x, d.y + self.origin.y))
    }

    /// The translation of the matrix from the coordinates that `params`
    /// maps to device px to target device px (its scale is the device
    /// scale): as [`Self::list_point_to_device`] places the origin.
    fn device_translation(&self) -> Point {
        if let Some(d) = self.device_offset() {
            Point::new(-d.x, -d.y)
        } else {
            let (s, scroll) = (self.params.scale, self.params.scroll);
            Point::new(-scroll.x * s - self.origin.x, -scroll.y * s - self.origin.y)
        }
    }

    /// The current drawing surface in target device px, or `None` while
    /// drawing is skipped. Layers that draw directly are not surfaces.
    fn surface_rect(&self) -> Option<Rect> {
        match self.layers.iter().rev().find(|l| !l.direct) {
            None => Some(Rect::new(
                0.0,
                0.0,
                self.target_size.0 as f32,
                self.target_size.1 as f32,
            )),
            Some(layer) => layer.pixmap.as_ref().map(|p| {
                Rect::new(
                    layer.origin.0 as f32,
                    layer.origin.1 as f32,
                    p.width() as f32,
                    p.height() as f32,
                )
            }),
        }
    }

    fn surface_mut(&mut self) -> Option<PixmapMut<'_>> {
        top_pixmap(&mut self.layers, self.target, self.target_size)
    }

    /// The rows from `top` to `bottom` (target device px) of the current
    /// surface as a pixmap of their own, with the place of its first row on
    /// the target. `None` while drawing is skipped or if the surface has
    /// none of the rows.
    fn surface_rows(&mut self, top: f32, bottom: f32) -> Option<(PixmapMut<'_>, f32)> {
        let surface = self.surface_rect()?;
        let (top, bottom) = (top.max(surface.y), bottom.min(surface.bottom()));
        if bottom <= top {
            return None;
        }
        let width = surface.width as usize;
        let (from, to) = ((top - surface.y) as usize, (bottom - surface.y) as usize);
        let Rasterizer { target, layers, .. } = self;
        let data: &mut [u8] = match layers.iter_mut().rev().find(|l| !l.direct) {
            None => target,
            Some(layer) => {
                layer.drawn = true;
                layer.pixmap.as_mut()?.data_mut()
            }
        };
        let rows = data.get_mut(from * width * 4..to * width * 4)?;
        let pixmap = PixmapMut::from_bytes(rows, width as u32, (to - from) as u32)?;
        Some((pixmap, top))
    }

    /// The parts of `area` (target device px) in the bands of
    /// [`SHADER_BAND`] rows of the page (ADR 0075), with the first row of
    /// each band on the target. A shader that starts its coordinates at the
    /// first row of its band (or of the surface, if that is lower) gives the
    /// same pixels at every scroll offset of whole device px. `None`
    /// without such an offset (inside a transform layer).
    fn shader_bands(&self, area: Rect) -> Option<Vec<(f32, Rect)>> {
        let d = self.device_offset()?;
        let band = |row: f32| ((row + d.y) / SHADER_BAND).floor();
        let (first, last) = (band(area.y), band(area.bottom() - 1.0));
        if !(first.is_finite() && last.is_finite()) || last - first > 1e4 {
            return None;
        }
        let mut parts = Vec::new();
        let mut k = first;
        while k <= last {
            let top = k * SHADER_BAND - d.y;
            let rows = Rect::new(area.x, top, area.width, SHADER_BAND);
            if let Some(part) = rows.intersection(&area) {
                parts.push((top, part));
            }
            k += 1.0;
        }
        Some(parts)
    }

    /// The part of the current surface inside the clip, in target device
    /// px.
    fn visible_area(&self) -> Option<Rect> {
        self.visible_in(self.surface_rect()?)
    }

    /// The part of `surface` (target device px) inside the clip.
    fn visible_in(&self, surface: Rect) -> Option<Rect> {
        match self.clips.last() {
            Some(clip) => clip.intersection(&surface),
            None => Some(surface),
        }
    }

    /// The part of the current surface that content fixed to the viewport
    /// can reach, which the enclosing clips do not clip (target device px):
    /// the surface, in a frame inside the frame's viewport.
    fn fixed_area(&self) -> Option<Rect> {
        let surface = self.surface_rect()?;
        match &self.viewport_clip {
            Some(clip) => clip.intersection(&surface),
            None => Some(surface),
        }
    }

    /// Draws on the current surface if a part of `bounds` (target device
    /// px) is visible. `paint` gets the surface, the transform from target
    /// device px to surface px, and the clip mask (`None` if `bounds` is
    /// inside the clip).
    fn draw(
        &mut self,
        bounds: Rect,
        paint: impl FnOnce(&mut PixmapMut<'_>, Transform, Option<&Mask>),
    ) {
        let Some(surface) = self.surface_rect() else {
            return;
        };
        let clip = self.clips.last().copied();
        let shown = self
            .visible_in(surface)
            .and_then(|v| v.intersection(&bounds));
        let in_region = |v: &Rect| {
            self.region
                .as_ref()
                .is_none_or(|r| r.touches(&v.outset(REGION_SLACK)))
        };
        if !shown.as_ref().is_some_and(in_region) {
            return;
        }
        let needs_mask = clip.is_some_and(|c| !c.contains_rect(&bounds, 0.0));
        if needs_mask && self.mask.is_none() {
            self.mask = clip.and_then(|c| clip_mask(c, surface));
            if self.mask.is_none() {
                return;
            }
        }
        let transform = Transform::from_translate(-surface.x, -surface.y);
        let Rasterizer {
            target,
            target_size,
            layers,
            mask,
            ..
        } = self;
        let Some(mut pixmap) = top_pixmap(layers, target, *target_size) else {
            return;
        };
        let mask = if needs_mask { mask.as_ref() } else { None };
        paint(&mut pixmap, transform, mask);
    }

    /// `area` (whole target device px) limited to the region of a raster
    /// of parts, for drawing whose pixels do not depend on its extent (a
    /// rectangle of whole pixels without anti-aliasing): the pieces inside
    /// the parts, which do not overlap; `area` itself without a region.
    fn pieces(&self, area: Rect) -> Vec<Rect> {
        match &self.region {
            None => vec![area],
            Some(region) => region.pieces(area),
        }
    }

    /// `area` (target device px) inside the bounding box of the region of a
    /// raster of parts (glyphs: each pixel is blended once); `None` if
    /// nothing is left.
    fn limit(&self, area: Rect) -> Option<Rect> {
        match &self.region {
            None => Some(area),
            Some(region) => region.bounds().intersection(&area),
        }
    }

    /// Starts a clip to `rect` (list coordinates), inside the open clip.
    fn push_rect_clip(&mut self, rect: Rect) {
        let device = snap(self.to_device(rect));
        let clip = match self.clips.last() {
            Some(c) => c.intersection(&device).unwrap_or_default(),
            None => device,
        };
        self.clips.push(clip);
        self.mask = None;
    }

    // ----- Opacity and mask groups -----

    /// Starts an opacity, mask or clip group.
    fn push_layer(&mut self, new: NewLayer) {
        let NewLayer {
            opacity,
            bounds,
            fixed_bounds: fixed,
            kind,
            escapes_clips,
        } = new;
        self.mask = None;
        let visible = if escapes_clips {
            self.fixed_area()
        } else {
            self.visible_area()
        };
        // The group's content, and its content fixed to the viewport where
        // it is at the viewport scroll offset (not moved by the enclosing
        // translations). Empty areas do not count.
        let non_empty = |r: &Rect| r.width > 0.0 && r.height > 0.0;
        let mut device = Some(bounds).filter(non_empty).map(|b| self.to_device(b));
        if let Some(fixed) = fixed.filter(non_empty) {
            let saved = std::mem::take(&mut self.translation);
            let at = self.to_device(fixed.translate(self.fixed_origin));
            self.translation = saved;
            device = Some(device.map_or(at, |d| d.union(&at)));
        }
        let area = visible
            .zip(device)
            .and_then(|(v, d)| snap_out(d).intersection(&v));
        // In a raster of parts, the layer matters only if it touches one.
        let area = area.filter(|a| {
            let region = self.region.as_ref();
            region.is_none_or(|r| r.touches(&a.outset(REGION_SLACK)))
        });
        // A mask group starts only if its work fits into the budget.
        let work = match (&kind, area) {
            (LayerKind::Mask(layers), Some(a)) => self.mask_work(a, layers),
            _ => 0,
        };
        let is_mask = matches!(kind, LayerKind::Mask(_));
        let area = area.filter(|_| !is_mask || self.mask_work_fits(work));
        let plain = matches!(kind, LayerKind::Opacity | LayerKind::Blend(_));
        let fallback = matches!(&kind, LayerKind::SvgClip(c) if c.rect_fallback);
        let layer = match area {
            Some(a) if opacity > 0.0 => {
                let pixmap = self.layer_pixmap(a.width as u32, a.height as u32);
                if pixmap.is_some() {
                    self.add_mask_work(work);
                }
                // A rounded overflow clip without a layer draws its content
                // directly, clipped to the rectangle.
                let rect_clip = pixmap.is_none() && fallback;
                if rect_clip {
                    self.push_rect_clip(bounds);
                }
                Layer {
                    direct: pixmap.is_none() && (plain || rect_clip),
                    pixmap,
                    origin: (a.x as i32, a.y as i32),
                    opacity,
                    kind,
                    rect_clip,
                    drawn: false,
                }
            }
            _ => Layer::new(None, false, (0, 0), opacity, kind),
        };
        self.layers.push(layer);
    }

    fn pop_layer(&mut self, images: &dyn ImageSource, fonts: &Glyphs<'_>) {
        self.mask = None;
        let Some(mut layer) = self.layers.pop() else {
            return;
        };
        if let LayerKind::Filter(_) = layer.kind {
            let LayerKind::Filter(filter) = std::mem::replace(&mut layer.kind, LayerKind::Opacity)
            else {
                return;
            };
            self.pop_filter(layer, *filter, images.raster_cache());
            return;
        }
        let Some(mut pixmap) = layer.pixmap else {
            if layer.rect_clip {
                self.clips.pop();
                self.mask = None;
            }
            return;
        };
        // The budget gets the layer's pixels back after its pixels are
        // final (a clip can crop the layer to a region).
        let layer_pixels = u64::from(pixmap.width()) * u64::from(pixmap.height());
        // Nothing drew into the layer of an opacity group (in a raster of
        // parts, the culling skipped all its items): it is transparent,
        // and compositing it changes no pixel.
        if self.region.is_some() && !layer.drawn && matches!(layer.kind, LayerKind::Opacity) {
            self.budget.layer_pixels = self.budget.layer_pixels.saturating_sub(layer_pixels);
            cull::count_layer_skipped();
            return;
        }
        let origin = layer.origin;
        let visible = match &layer.kind {
            LayerKind::Opacity | LayerKind::Blend(_) | LayerKind::Filter(_) => true,
            LayerKind::Mask(layers) => {
                self.apply_mask(&mut pixmap, layer.origin, layers, images, fonts)
            }
            LayerKind::SvgClip(c) => {
                match self.apply_svg_clip(&mut pixmap, layer.origin, &c.clip, &c.transform, images)
                {
                    ClipResult::Applied => true,
                    ClipResult::Hidden => false,
                    // The content stays inside the layer, which is the
                    // rectangle of the clip: only the corners stay square.
                    ClipResult::OverBudget => c.rect_fallback,
                }
            }
        };
        self.budget.layer_pixels = self.budget.layer_pixels.saturating_sub(layer_pixels);
        let Some(parent) = self.surface_rect().filter(|_| visible) else {
            return;
        };
        let plain = !matches!(layer.kind, LayerKind::Blend(_))
            && layer.opacity.to_bits() == 1.0f32.to_bits();
        if plain {
            let area = layer_rect(&pixmap, origin);
            self.blend_layer(&pixmap, origin, &[area]);
            return;
        }
        let Some((pixmap, origin)) = self.crop(pixmap, origin) else {
            return;
        };
        let x = origin.0 - parent.x as i32;
        let y = origin.1 - parent.y as i32;
        let blend_mode = match layer.kind {
            LayerKind::Blend(mode) => blend_mode(mode),
            _ => tiny_skia::BlendMode::SourceOver,
        };
        if matches!(layer.kind, LayerKind::Blend(_))
            && self.blend_through_clip_layers(&pixmap, origin, (layer.opacity, blend_mode))
        {
            return;
        }
        let paint = PixmapPaint {
            opacity: layer.opacity,
            blend_mode,
            ..PixmapPaint::default()
        };
        if let Some(mut surface) = self.surface_mut() {
            surface.draw_pixmap(x, y, pixmap.as_ref(), &paint, Transform::identity(), None);
        }
    }

    /// Draws a layer `pixmap` at `origin` (target device px) over the
    /// surface with source-over and opacity 1: the pixels inside `areas`
    /// (whole device px that do not overlap), in a raster of parts only
    /// those inside the parts.
    fn blend_layer(&mut self, pixmap: &Pixmap, origin: (i32, i32), areas: &[Rect]) {
        let Some(surface) = self.surface_rect() else {
            return;
        };
        let pieces: Vec<Rect> = areas.iter().flat_map(|a| self.pieces(*a)).collect();
        let (left, top) = (surface.x as i32, surface.y as i32);
        let at = (origin.0 - left, origin.1 - top);
        let Some(mut surface) = self.surface_mut() else {
            return;
        };
        for r in pieces {
            let limit = (
                r.x as i32 - left,
                r.y as i32 - top,
                r.right() as i32 - left,
                r.bottom() as i32 - top,
            );
            composite::blend_over(&mut surface, at, pixmap, Some(limit));
        }
    }

    /// The part of a layer at `origin` (target device px) inside the region
    /// of a raster of parts, with its origin: compositing is the same for
    /// each pixel. `None` if no part is inside.
    fn crop(&self, pixmap: Pixmap, origin: (i32, i32)) -> Option<(Pixmap, (i32, i32))> {
        let Some(region) = &self.region else {
            return Some((pixmap, origin));
        };
        let rect = layer_rect(&pixmap, origin);
        if !region.touches(&rect) {
            return None;
        }
        let part = region.bounds().intersection(&rect)?;
        if part == rect {
            return Some((pixmap, origin));
        }
        let cropped = part_of(&pixmap, origin, part)?;
        Some((cropped, (part.x as i32, part.y as i32)))
    }

    /// A new transparent pixmap for a layer, if it fits into the budget of
    /// layer pixels.
    fn layer_pixmap(&mut self, width: u32, height: u32) -> Option<Pixmap> {
        let pixels = u64::from(width) * u64::from(height);
        if self.budget.layer_pixels + pixels > self.budget.max_layer_pixels {
            self.budget.skipped.layers = true;
            return None;
        }
        let pixmap = Pixmap::new(width, height)?;
        self.add_layer_pixels(pixels);
        Some(pixmap)
    }

    /// Adds `pixels` to the open layer pixels of the budget.
    fn add_layer_pixels(&mut self, pixels: u64) {
        self.budget.layer_pixels += pixels;
        self.budget.layer_high = self.budget.layer_high.max(self.budget.layer_pixels);
    }

    /// Returns the pixels of a layer's pixmap to the budget.
    fn release(&mut self, pixmap: &Pixmap) {
        let pixels = u64::from(pixmap.width()) * u64::from(pixmap.height());
        self.budget.layer_pixels = self.budget.layer_pixels.saturating_sub(pixels);
    }

    // ----- Rectangles and borders -----

    fn fill_rect(&mut self, rect: Rect, radii: &Radii, color: Rgba) {
        if color.is_transparent() {
            return;
        }
        let device = self.to_device(rect);
        if has_rounded_corner(radii) {
            // Like Chromium, the box is snapped to device pixels also with
            // rounded corners; only the corners are anti-aliased.
            let device = snap(device);
            let radii = scale_radii(radii, self.params.scale);
            let Some(path) = rounded_rect_path(device, &radii) else {
                return;
            };
            let paint = solid_paint(color, true);
            self.draw(device, |p, t, m| {
                p.fill_path(&path, &paint, FillRule::Winding, t, m);
            });
        } else {
            let paint = solid_paint(color, false);
            for piece in self.pieces(snap(device)) {
                let Some(r) = skia_rect(piece) else {
                    continue;
                };
                self.draw(piece, |p, t, m| p.fill_rect(r, &paint, t, m));
            }
        }
    }

    // ----- Text -----

    fn text(
        &mut self,
        origin: Point,
        (font, size, smoothing): (swb_text::FontId, f32, swb_text::Smoothing),
        glyphs: &[swb_layout::PositionedGlyph],
        (color, stroke): (Rgba, Option<f32>),
        fonts: &Glyphs<'_>,
    ) {
        if color.is_transparent() {
            return;
        }
        let Some(visible) = self.visible_area().and_then(|v| self.limit(v)) else {
            return;
        };
        let scale = self.params.scale;
        let device_size = size * scale;
        // The work bound of a stroke.
        let stroke = match stroke {
            Some(width) => match used_stroke_width(size, width) {
                Some(used) => Some(used),
                None => return,
            },
            None => None,
        };
        let start = self.to_device_point(origin);
        // Halves round up, also above the target: a baseline moved by whole
        // px rounds to the row moved by them (ADR 0075).
        let baseline_y = round_half_up(start.y);
        if fonts.has_pictures(font) {
            if stroke.is_none() {
                self.pictures((font, device_size), glyphs, start, color.a, fonts);
            }
            return;
        }
        // The glyphs that can reach the visible area (the same margins as
        // `DisplayItem::bounds`), before masks are made.
        let shown: Vec<_> = glyphs
            .iter()
            .filter_map(|g| {
                let x = start.x + g.x * scale;
                let y = baseline_y + (g.y * scale).round();
                let hidden = x - device_size > visible.right()
                    || x + 4.0 * device_size < visible.x
                    || y - 3.0 * device_size > visible.bottom()
                    || y + 2.0 * device_size < visible.y;
                let (pixel_x, subpixel) = subpixel_position(x);
                (!hidden).then_some((g.id, subpixel, pixel_x as i64, y as i64))
            })
            .collect();
        if shown.is_empty() {
            return;
        }
        let style = MaskStyle {
            font,
            size: device_size,
            stroke: stroke.map(|width| (width * scale, StrokeJoin::Miter)),
            smoothing,
            turn: None,
        };
        self.glyph_masks(&style, &shown, color, fonts);
    }

    /// Draws the masks of the glyphs `shown`: each with its offset in quarter pixels and its
    /// pen position in whole device pixels.
    fn glyph_masks(
        &mut self,
        style: &MaskStyle,
        shown: &[(swb_text::GlyphId, u8, i64, i64)],
        color: Rgba,
        fonts: &Glyphs<'_>,
    ) {
        let (Some(surface), Some(visible)) = (
            self.surface_rect(),
            self.visible_area().and_then(|v| self.limit(v)),
        ) else {
            return;
        };
        // The clip in surface px.
        let clip = Rect::new(
            visible.x - surface.x,
            visible.y - surface.y,
            visible.width,
            visible.height,
        );
        let Some(mut pixmap) = self.surface_mut() else {
            return;
        };
        // First the masks, so that the threads of other bands do not wait for the drawing;
        // a part of them at a time, because large ones are not kept by the cache.
        let size = fonts.used_size(style.font, style.size);
        let side = (size + style.stroke.map_or(0.0, |(width, _)| width)).max(1.0);
        let at_once = (MASK_BYTES_AT_ONCE / (side * side)).clamp(1.0, 4096.0) as usize;
        let mut masks = Vec::with_capacity(shown.len().min(at_once));
        for shown in shown.chunks(at_once) {
            fonts.masks(style, shown.iter().map(|g| (g.0, g.1)), |m| masks.push(m));
            for (&(_, _, x, y), mask) in shown.iter().zip(masks.drain(..)) {
                let Some(mask) = mask else {
                    continue;
                };
                let left = x.saturating_add(i64::from(mask.left)) - surface.x as i64;
                let top = y.saturating_add(i64::from(mask.top)) - surface.y as i64;
                let alpha = AlphaMask {
                    data: &mask.data,
                    width: mask.width,
                    height: mask.height,
                };
                blit_mask(&mut pixmap, &alpha, (left, top), color, clip);
            }
        }
    }

    /// Draws glyphs that are turned or stretched, each from a mask of its turned outline.
    /// Chrome puts the baseline on a whole pixel if it is parallel to an axis, and else the
    /// glyph on a quarter of a pixel in both directions (measured).
    fn svg_text(&mut self, text: &SvgText, fonts: &Glyphs<'_>) {
        let Some(visible) = self.visible_area().and_then(|v| self.limit(v)) else {
            return;
        };
        let scale = self.params.scale;
        let Matrix { a, b, c, d, .. } = text.transform;
        let size = (a * d - b * c).abs().sqrt();
        if text.color.is_transparent() || !(size > 0.0 && size.is_finite()) {
            return;
        }
        let stroke = match text.stroke {
            Some((width, join)) => match used_stroke_width(text.size, width) {
                Some(used) => Some((used * size * scale, join)),
                None => return,
            },
            None => None,
        };
        let is_zero = |v: f32| v.abs() <= size * 1e-5;
        let (level, upright) = (is_zero(b) && is_zero(c), is_zero(a) && is_zero(d));
        let device_size = text.size * size * scale;
        let style = MaskStyle {
            font: text.font,
            size: device_size,
            stroke,
            smoothing: text.smoothing,
            turn: (!level || !is_zero(a - d) || a < 0.0).then(|| [a, b, c, d].map(|v| v / size)),
        };
        // The farthest point of a glyph from its pen position (`DisplayItem::bounds`).
        let stretch = a.hypot(b).max(c.hypot(d)) * scale;
        let reach = 5.0 * (text.size + text.stroke.map_or(0.0, |s| s.0)) * stretch + 2.0;
        let start = self.to_device_point(text.transform.apply(Point::default()));
        // A pen position on a whole pixel, as that of an upright baseline.
        let whole = |start: f32, offset: f32| (round_half_up(start) + offset.round(), 0);
        let shown: Vec<_> = (text.glyphs.iter())
            .filter_map(|g| {
                let (x, y) = ((a * g.x + c * g.y) * scale, (b * g.x + d * g.y) * scale);
                let (x, part_x) = if upright {
                    whole(start.x, x)
                } else {
                    subpixel_position(start.x + x)
                };
                let (y, part_y) = if level {
                    whole(start.y, y)
                } else {
                    subpixel_position(start.y + y)
                };
                let hidden = x - reach > visible.right()
                    || x + reach < visible.x
                    || y - reach > visible.bottom()
                    || y + reach < visible.y;
                let part = swb_text::subpixel_offset(part_x, part_y);
                (!hidden).then_some((g.id, part, x as i64, y as i64))
            })
            .collect();
        if !shown.is_empty() {
            self.glyph_masks(&style, &shown, text.color, fonts);
        }
    }

    /// Draws glyphs that are pictures (emoji) with the opacity `alpha`, in
    /// squares of whole device pixels. `start` is the pen position in device
    /// pixels.
    fn pictures(
        &mut self,
        (font, device_size): (swb_text::FontId, f32),
        glyphs: &[swb_layout::PositionedGlyph],
        start: Point,
        alpha: u8,
        fonts: &Glyphs<'_>,
    ) {
        let scale = self.params.scale;
        let baseline = start.y.round();
        for g in glyphs {
            let (x, y) = (
                (start.x + g.x * scale).round(),
                baseline + (g.y * scale).round(),
            );
            // Before the picture is read from the font file.
            let reach = Rect::new(
                x - device_size,
                y - 2.0 * device_size,
                4.0 * device_size,
                4.0 * device_size,
            );
            if self
                .visible_area()
                .and_then(|v| v.intersection(&reach))
                .is_none()
            {
                continue;
            }
            let Some(glyph) = fonts.color_glyph(font, g.id, device_size) else {
                continue;
            };
            let picture = &*glyph.picture;
            let Some(pixels) =
                tiny_skia::PixmapRef::from_bytes(&picture.data, picture.width, picture.height)
            else {
                continue;
            };
            let square = Rect::new(x, y + glyph.top, glyph.side, glyph.side);
            let Some(area) = skia_rect(square) else {
                continue;
            };
            let (sx, sy) = (
                glyph.side / picture.width as f32,
                glyph.side / picture.height as f32,
            );
            let quality = if sx == 1.0 && sy == 1.0 {
                FilterQuality::Nearest
            } else {
                FilterQuality::Bilinear
            };
            let paint = Paint {
                shader: Pattern::new(
                    pixels,
                    SpreadMode::Pad,
                    quality,
                    f32::from(alpha) / 255.0,
                    Transform::from_row(sx, 0.0, 0.0, sy, square.x, square.y),
                ),
                anti_alias: false,
                ..Paint::default()
            };
            self.draw(square, |p, t, m| p.fill_rect(area, &paint, t, m));
        }
    }

    // ----- Images and gradients -----

    /// Draws a raster image, or a vector image rendered for the device
    /// pixel size of `tile`. The fonts are those of the page.
    fn decoded_image(
        &mut self,
        image: &DecodedImage,
        (cache, fonts): (Option<&VectorCache>, &Glyphs<'_>),
        (area, tile, clip): (Rect, Rect, Rect),
        edges: Edges,
    ) {
        let svg = match image.kind() {
            ImageKind::Raster(pixmap) => {
                return self.image(pixmap, Some(image.reductions()), (area, tile, clip), edges);
            }
            ImageKind::Vector(svg) => svg,
        };
        let Some(size) = vector_render_size(self.to_device(tile)) else {
            return;
        };
        let concrete = (tile.width, tile.height);
        let pixmap = match cache {
            Some(cache) => cache.get(svg, size, concrete, self.vectors, fonts),
            None if self.vectors.take(svg.render_work(size, concrete)) => {
                svg.render(size, concrete, fonts).map(Arc::new)
            }
            None => None,
        };
        if let Some(pixmap) = pixmap {
            let edges = match edges {
                Edges::Soft => Edges::Soft,
                _ => Edges::Snapped,
            };
            self.image(&pixmap, None, (area, tile, clip), edges);
        }
    }

    /// Draws `pixmap` as `tile` inside `area` and `clip`. With `levels`, a
    /// large reduction is drawn from a reduced level (see [`crate::reduce`]).
    /// With [`Edges::SnappedBySize`] a single image snaps to the pixels by rounding the
    /// origin and the size of its rectangle (a video frame, see
    /// [`ImageSource::rounds_size`]), and its area is that rectangle inside
    /// the snapped clip.
    fn image(
        &mut self,
        pixmap: &Pixmap,
        levels: Option<&Reductions>,
        (area, tile, clip): (Rect, Rect, Rect),
        edges: Edges,
    ) {
        let rounds_size = edges == Edges::SnappedBySize;
        if tile.width <= 0.0 || tile.height <= 0.0 {
            return;
        }
        let Some(area) = area.intersection(&clip) else {
            return;
        };
        let tiled = is_tiled(area, tile);
        let device_tile = self.to_device(tile);
        // Chromium draws a single image into its pixel-snapped rectangle.
        let (tile, area) = if tiled {
            (device_tile, snap(self.to_device(area)))
        } else if edges == Edges::Soft {
            (device_tile, self.to_device(area))
        } else if rounds_size {
            let tile = snap_by_size(device_tile);
            let area = tile.intersection(&snap(self.to_device(clip)));
            let Some(area) = area else {
                return;
            };
            (tile, area)
        } else {
            (snap(device_tile), snap(self.to_device(area)))
        };
        // A large image is drawn in bands, without a mask where the clip is a
        // rectangle of whole pixels (a mask of 0 and 255).
        let soft = edges == Edges::Soft && !is_whole(area);
        let in_bands = !tiled && !soft && parallel::in_bands(tile.width, tile.height);
        let area = match self.clips.last() {
            Some(clip) if in_bands && is_whole(*clip) => {
                let Some(area) = area.intersection(clip) else {
                    return;
                };
                area
            }
            _ => area,
        };
        let pieces = self.pieces(area);
        if pieces.is_empty() {
            return;
        }
        // A large reduction is drawn from an averaged level: bilinear
        // sampling of the original skips most source pixels and aliases
        // (thin lines drop out).
        // Nearest-pixel scaling (`image-rendering: pixelated`) samples the
        // original.
        let levels = levels.filter(|_| !self.nearest_images);
        let reduced = levels.and_then(|levels| {
            levels.level(
                pixmap,
                tile.width / pixmap.width() as f32,
                tile.height / pixmap.height() as f32,
                &mut self.vectors.reduce,
            )
        });
        let pixmap = reduced.as_deref().unwrap_or(pixmap);
        let sx = tile.width / pixmap.width() as f32;
        let sy = tile.height / pixmap.height() as f32;
        let unscaled = (sx - 1.0).abs() < 0.01 && (sy - 1.0).abs() < 0.01;
        let between = edges == Edges::Soft && !is_whole(tile);
        let quality = if self.nearest_images || (unscaled && !between) {
            FilterQuality::Nearest
        } else {
            FilterQuality::Bilinear
        };
        // A single image clamps at its edges; repeating one would blend
        // the opposite edge into the border pixels.
        let spread = if tiled {
            SpreadMode::Repeat
        } else {
            SpreadMode::Pad
        };
        // A video frame (`rounds_size`) is opaque (the pipeline converts it to RGBA with alpha
        // 255): Source gives the pixels of SourceOver (within 1 level per channel at an
        // anti-aliased edge of a fractional rectangle) and skips the read of the destination.
        // Under a clip mask (an open `PushClip` that cuts the piece) Source would write
        // transparent pixels where the coverage is below 1, so the draw uses SourceOver there.
        let (blend_mode, opacity) = self.image_blend.unwrap_or(if rounds_size {
            (tiny_skia::BlendMode::Source, 1.0)
        } else {
            (tiny_skia::BlendMode::SourceOver, 1.0)
        });
        // Nearest-pixel scaling samples the source under the center of each
        // device pixel; a center exactly on the edge between two source
        // pixels takes the upper-left one in Chromium (measured: scale 2.5,
        // device pixel 2 shows source pixel 0, case `canvas-css-fit-1280x800`),
        // so the samples move by 1/1024 of a source pixel to the upper left.
        let (nudge_x, nudge_y) = if self.nearest_images {
            (sx / 1024.0, sy / 1024.0)
        } else {
            (0.0, 0.0)
        };
        let paint = Paint {
            shader: Pattern::new(
                pixmap.as_ref(),
                spread,
                quality,
                opacity,
                Transform::from_row(sx, 0.0, 0.0, sy, tile.x + nudge_x, tile.y + nudge_y),
            ),
            blend_mode,
            anti_alias: soft,
            ..Paint::default()
        };
        // A single image with opacity 1 that is drawn over the surface, or
        // instead of its pixels (`rounds_size`), can take a fast path with
        // the same bytes.
        let over_surface = match blend_mode {
            tiny_skia::BlendMode::SourceOver => Some(true),
            tiny_skia::BlendMode::Source => Some(false),
            _ => None,
        };
        let plain = over_surface.filter(|_| !tiled && opacity == 1.0 && !paint.anti_alias);
        let fast = plain.and_then(|over| FastImage::choose(over, tile, quality, (sx, sy)));
        for piece in pieces {
            if let Some(fast) = fast
                && self.draw_fast(piece, pixmap, tile, fast)
            {
                continue;
            }
            self.image_piece(piece, &paint, in_bands);
        }
    }

    /// Draws `piece` of an image with `paint`: the general path.
    fn image_piece(&mut self, piece: Rect, paint: &Paint<'_>, in_bands: bool) {
        let Some(r) = skia_rect(piece) else {
            return;
        };
        self.draw(piece, |p, t, m| {
            if paint.anti_alias {
                // A path also where `fill_rect` has a way of its own, which gives other levels:
                // the parts of a frame must agree.
                let path = PathBuilder::from_rect(r);
                p.fill_path(&path, paint, FillRule::Winding, t, m);
            } else if in_bands && m.is_none() {
                parallel::fill_in_bands(p, r, paint, t);
            } else if m.is_some() && paint.blend_mode == tiny_skia::BlendMode::Source {
                let mut over = paint.clone();
                over.blend_mode = tiny_skia::BlendMode::SourceOver;
                p.fill_rect(r, &over, t, m);
            } else {
                p.fill_rect(r, paint, t, m);
            }
        });
    }
}

/// How the rectangle of an image meets the pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edges {
    /// Its edges go to the next line between pixels.
    Snapped,
    /// Its origin and its size are rounded ([`ImageSource::rounds_size`]).
    SnappedBySize,
    /// It stays where it is, with soft edges.
    Soft,
}

impl Edges {
    /// The edges of an item that is `snapped` with an image that `rounds_size`.
    pub(crate) fn of(snapped: bool, rounds_size: bool) -> Edges {
        match (snapped, rounds_size) {
            (false, _) => Edges::Soft,
            (true, true) => Edges::SnappedBySize,
            (true, false) => Edges::Snapped,
        }
    }
}

/// True if the edges of `r` lie between pixels.
fn is_whole(r: Rect) -> bool {
    [r.x, r.y, r.right(), r.bottom()]
        .iter()
        .all(|v| v.fract() == 0.0)
}

/// The rectangle of a layer `pixmap` at `origin`.
fn layer_rect(pixmap: &Pixmap, origin: (i32, i32)) -> Rect {
    Rect::new(
        origin.0 as f32,
        origin.1 as f32,
        pixmap.width() as f32,
        pixmap.height() as f32,
    )
}

/// The part `part` (whole target device px inside the layer) of a layer
/// `pixmap` at `origin`.
fn part_of(pixmap: &Pixmap, origin: (i32, i32), part: Rect) -> Option<Pixmap> {
    pixmap.clone_rect(tiny_skia::IntRect::from_xywh(
        part.x as i32 - origin.0,
        part.y as i32 - origin.1,
        part.width as u32,
        part.height as u32,
    )?)
}

/// A rendered mask layer.
enum LayerPixels {
    /// Transparent black everywhere.
    Transparent,
    /// The rendered layer, and the coverage of its painting area if the
    /// composite needs it.
    Pixels(Pixmap, Option<Mask>),
    /// Not rendered: the temporary layer did not fit into the layer
    /// budget.
    OverBudget,
}

#[cfg(test)]
mod tests;
