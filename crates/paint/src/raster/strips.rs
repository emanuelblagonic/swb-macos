//! The entry points of the rasterizer: a whole target, a tall target in
//! strips, and parts of a target (a region), and the rasterization of one
//! strip with its own budgets.

use swb_layout::{Point, Rect, StickyCache};
use swb_style::Rgba;
use swb_text::{FontContext, Glyphs};
use tiny_skia::Pixmap;

use super::bands::{self, Shared};
use super::region::Region;
use super::share::Share;
use super::{
    Budget, FrameNesting, ImageSource, MAX_FILTER_PIXELS, MAX_GROUP_LAYER_PIXELS, MAX_MASK_PIXELS,
    MAX_TRANSFORM_PIXELS, PixelRect, REGION_SLACK, ROW_COST_PIXELS, RasterParams, RasterReport,
    Rasterizer, Skipped, path, to_skia_color,
};
use crate::display_list::DisplayList;
use crate::group_bounds::transform_ends;
use crate::svg::FrameBudget;

/// Rasterizes a display list into `target`. The target is not cleared.
///
/// New renderings of SVG images share one work budget per call. When it is
/// used up, later SVG images are drawn from a cached rendering of another
/// size, or not at all; a later call (a repaint) renders them if its budget
/// allows. Normal pages stay far below the budget. The layers of nested
/// opacity, mask, transform and clip groups share a memory budget
/// ([`MAX_GROUP_LAYER_PIXELS`]); masks ([`MAX_MASK_PIXELS`]), transform
/// layers ([`MAX_TRANSFORM_PIXELS`]) and the paths and clip paths of inline
/// SVG ([`path::MAX_PATH_WORK`]) have work budgets.
pub fn rasterize(
    list: &DisplayList,
    target: &mut Pixmap,
    params: RasterParams,
    fonts: &mut FontContext,
    images: &dyn ImageSource,
) -> RasterReport {
    let rows = target.height();
    rasterize_in_strips(list, target, params, rows, fonts, images)
}

/// Fills `target` with `background` and rasterizes a display list into it, as
/// [`rasterize`] does; a large target on several threads (`raster/bands.rs`).
pub fn rasterize_frame(
    list: &DisplayList,
    target: &mut Pixmap,
    params: RasterParams,
    background: Rgba,
    fonts: &mut FontContext,
    images: &dyn ImageSource,
) -> RasterReport {
    let (width, height) = (target.width(), target.height());
    let whole = PixelRect::from_edges(0, 0, width, height);
    if let Some(rows) = bands::plan((width, height), &[whole], true) {
        let shared = Shared {
            list,
            ends: &transform_ends(&list.items),
            params,
            glyphs: &fonts.glyphs(),
            images,
            size: (width, height),
            layer_origin: None,
            background: Some(background),
        };
        let done = bands::rasterize(&shared, target.data_mut(), &[whole], rows);
        if let Some((skipped, vectors)) = done {
            return finish_report(&vectors, skipped);
        }
    }
    crate::fill(target, background);
    rasterize(list, target, params, fonts, images)
}

/// [`rasterize`] in strips of at most `strip_rows` device rows (at least
/// 1), as if each strip were a viewport of its own: the budgets of group
/// layers, masks, transform layers and paths apply to each strip, and
/// opacity and mask layers are at most a strip high. Fixed and sticky boxes
/// are placed for `params.scroll` in every strip. The strips have equal
/// heights (the last one can be lower, by fewer rows than there are
/// strips), and all get the budgets of that height. Each strip is drawn in
/// place in the target's rows. The SVG rendering budget is shared by all
/// strips. Device coordinates are computed as in one pass and then
/// shifted by the strip's row, so rounding is the same; results can still
/// differ by a few levels in single pixels: anti-aliased edges of paths
/// that cross a strip boundary (tiny-skia clips them to the strip), and
/// filtered images and gradients (positions in the image or along the
/// gradient are computed relative to the strip).
pub fn rasterize_in_strips(
    list: &DisplayList,
    target: &mut Pixmap,
    params: RasterParams,
    strip_rows: u32,
    fonts: &mut FontContext,
    images: &dyn ImageSource,
) -> RasterReport {
    let mut vectors = FrameBudget::new();
    let (width, height) = (target.width(), target.height());
    let rows = equal_strip_rows(height, strip_rows);
    let row_bytes = width as usize * 4;
    let mut skipped = Skipped::default();
    let ends = transform_ends(&list.items);
    let glyphs = fonts.glyphs();
    for (k, data) in target
        .data_mut()
        .chunks_mut(rows as usize * row_bytes)
        .enumerate()
    {
        let strip = Strip {
            height: data_rows(data.len(), row_bytes),
            data,
            width,
            origin: (0, (k as u32 * rows) as i32),
            on_grid: false,
            budget_rows: rows,
        };
        let s = rasterize_strip(
            list,
            &ends,
            strip,
            params,
            None,
            (&mut vectors, None),
            &glyphs,
            images,
        );
        skipped.merge(s);
    }
    finish_report(&vectors, skipped)
}

/// Logs what the budgets left out, and makes the report.
fn finish_report(vectors: &FrameBudget, skipped: Skipped) -> RasterReport {
    if vectors.skipped() {
        log::warn!(
            "SVG images: the rendering budget of this frame ran out; some images \
             use a rendering of another size or are not drawn"
        );
    }
    if vectors.reduce.skipped() {
        log::warn!(
            "images: the work budget for reduced copies ran out in this frame; some images \
             are drawn from a larger level (coarser), a later repaint continues"
        );
    }
    skipped.warn();
    RasterReport {
        incomplete: vectors.skipped() || vectors.reduce.skipped() || skipped.any(),
    }
}

/// Rasterizes the parts `rects` of `target` (device px; clamped to the
/// target) and leaves its other pixels as they are (ADR 0044 section 18).
/// Each part is filled with `background` first (`None`: the part keeps the
/// target's pixels below the list, for lists drawn over the page) and
/// drawn as a full [`rasterize`] of the target draws it: the pixels inside
/// the parts equal those of a full raster bit for bit, if the target's
/// pixels there were those of the full raster below the list.
///
/// How: overlapping parts become their bounding box, and all parts are
/// drawn in one pass into a scratch pixmap of the target's size, so that
/// every pixmap that the rasterizer uses (the target, the layers of groups)
/// has the size and position that it has in a full raster; only the items
/// are culled to the parts, and the drawing whose pixels do not depend on
/// its extent (rectangles, images, gradients, glyphs, the composite of
/// layers) is limited to them. Anti-aliased paths, clip paths, masks and
/// the layers of transforms are drawn as in a full raster, so their pixels
/// do not depend on the parts. A filter draws its content in the parts
/// grown by what the filter reads. The pass gets the budgets of the whole
/// target, so it draws everything a full raster draws (it draws fewer
/// items). A caller must make each part that touches the box of a
/// `backdrop-filter` hold all of it (`crate::damage`): the filter reads the
/// whole box.
pub fn rasterize_region(
    list: &DisplayList,
    target: &mut Pixmap,
    params: RasterParams,
    rects: &[PixelRect],
    background: Option<Rgba>,
    fonts: &mut FontContext,
    images: &dyn ImageSource,
) -> RasterReport {
    let whole = (target, None);
    rasterize_part(list, whole, params, rects, background, fonts, images)
}

/// [`rasterize_region`], for a target that is a part of a layer (`crate::scene`)
/// with `layer_origin`, the device px of its first pixel (which can be negative).
pub(crate) fn rasterize_part(
    list: &DisplayList,
    (target, layer_origin): (&mut Pixmap, Option<(i32, i32)>),
    params: RasterParams,
    rects: &[PixelRect],
    background: Option<Rgba>,
    fonts: &mut FontContext,
    images: &dyn ImageSource,
) -> RasterReport {
    let (width, height) = (target.width(), target.height());
    let parts: Vec<PixelRect> = rects
        .iter()
        .map(|r| r.clamp_to(width, height))
        .filter(|r| !r.is_empty())
        .collect();
    if parts.is_empty() {
        return RasterReport::default();
    }
    // One pass for all parts (of a band), so that the work of a drawing that
    // does not depend on the parts (a layer's clip path) is done once. The
    // parts are made disjoint, so that each pixel is drawn once.
    let Some(region) = Region::new(parts.iter().map(|p| p.to_rect()).collect()) else {
        return RasterReport::default();
    };
    let parts = bands::parts_of(&region);
    let shared = Shared {
        list,
        ends: &transform_ends(&list.items),
        params,
        glyphs: &fonts.glyphs(),
        images,
        size: (width, height),
        layer_origin,
        background,
    };
    let rows = bands::plan(shared.size, &parts, background.is_some());
    let done = rows
        .and_then(|rows| bands::rasterize(&shared, target.data_mut(), &parts, rows))
        .or_else(|| bands::rasterize(&shared, target.data_mut(), &parts, height));
    let Some((skipped, vectors)) = done else {
        return RasterReport::default();
    };
    finish_report(&vectors, skipped)
}

/// A rectangle of whole device px as a [`PixelRect`].
pub(super) fn pixel_part(r: Rect) -> PixelRect {
    let edge = |v: f32| v.max(0.0) as u32;
    PixelRect::from_edges(edge(r.x), edge(r.y), edge(r.right()), edge(r.bottom()))
}

/// Fills the pixels of `part` with `color` in `data`, rows of `width` pixels.
pub(super) fn fill_part(data: &mut [u8], width: u32, part: PixelRect, color: Rgba) {
    let pixel = to_skia_color(color).premultiply().to_color_u8();
    let bytes = [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()];
    // The first row is filled pixel by pixel, the others are copies of it
    // (a copy is much faster than the per-pixel loop).
    let span = |row: u32| {
        let from = (row as usize * width as usize + part.x as usize) * 4;
        from..from + part.width as usize * 4
    };
    let Some(first) = data.get_mut(span(part.y)) else {
        return;
    };
    for px in first.as_chunks_mut::<4>().0 {
        *px = bytes;
    }
    for row in part.y + 1..part.bottom() {
        if span(row).end > data.len() {
            break;
        }
        data.copy_within(span(part.y), span(row).start);
    }
}

/// Copies the pixels of `part` from one image to another one. Both have rows of
/// `width` pixels; each comes with the row of the target that it starts at.
pub(super) fn copy_part(
    (from, from_top): (&[u8], u32),
    (to, to_top): (&mut [u8], u32),
    width: u32,
    part: PixelRect,
) {
    for row in part.y..part.bottom() {
        let span = |top: u32| {
            let line = row.checked_sub(top)? as usize;
            let start = (line * width as usize + part.x as usize) * 4;
            Some(start..start + part.width as usize * 4)
        };
        if let (Some(a), Some(b)) = (
            span(from_top).and_then(|s| from.get(s)),
            span(to_top).and_then(|s| to.get_mut(s)),
        ) {
            b.copy_from_slice(a);
        }
    }
}

/// The height of equal strips for a target of `height` rows and strips of
/// at most `max_rows` rows: `height` split into the fewest strips, as
/// equal as possible (the last one can be lower).
pub(super) fn equal_strip_rows(height: u32, max_rows: u32) -> u32 {
    let height = height.max(1);
    let count = height.div_ceil(max_rows.clamp(1, height));
    height.div_ceil(count)
}

/// The number of rows in `bytes` bytes of rows of `row_bytes` bytes.
fn data_rows(bytes: usize, row_bytes: usize) -> u32 {
    u32::try_from(bytes / row_bytes.max(1)).unwrap_or(u32::MAX)
}

/// One strip of the target: its rows, in place.
pub(super) struct Strip<'a> {
    /// The strip's pixels (premultiplied RGBA, rows of `width` pixels).
    data: &'a mut [u8],
    width: u32,
    height: u32,
    /// The device px of the strip's first pixel: its place in the target.
    origin: (i32, i32),
    /// True for a part of a layer (`Rasterizer::on_grid`).
    on_grid: bool,
    /// The rows of a strip for the budgets (all strips of a target get the
    /// same budgets).
    budget_rows: u32,
}

impl<'a> Strip<'a> {
    /// The strip that is a whole target of `size`: the picture, or with
    /// `layer_origin` a part of a layer whose first pixel is this device px.
    pub(super) fn whole(
        data: &'a mut [u8],
        (width, height): (u32, u32),
        layer_origin: Option<(i32, i32)>,
    ) -> Strip<'a> {
        Strip {
            data,
            width,
            height,
            origin: layer_origin.unwrap_or_default(),
            on_grid: layer_origin.is_some(),
            budget_rows: height,
        }
    }
}

/// Rasterizes one strip of the target. `ends` comes from [`transform_ends`].
/// With `region` (device px of the strip), only the pixels there matter
/// (see [`rasterize_region`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn rasterize_strip(
    list: &DisplayList,
    ends: &[usize],
    Strip {
        data,
        width,
        height,
        origin,
        on_grid,
        budget_rows,
    }: Strip<'_>,
    params: RasterParams,
    region: Option<Region>,
    (vectors, share): (&mut FrameBudget, Option<&Share>),
    fonts: &Glyphs<'_>,
    images: &dyn ImageSource,
) -> Skipped {
    // The strip (or the region) in CSS px, 1 device px larger on every
    // side: snapping can move a thin rectangle into the next row.
    let s = params.scale;
    let origin = Point::new(origin.0 as f32, origin.1 as f32);
    let viewport = match region.as_ref().map(Region::bounds) {
        None => Rect::new(
            params.scroll.x + (origin.x - 1.0) / s,
            params.scroll.y + (origin.y - 1.0) / s,
            (width as f32 + 2.0) / s,
            (height as f32 + 2.0) / s,
        ),
        // A region culls with more slack (see `REGION_SLACK`).
        Some(area) => {
            let m = REGION_SLACK + 1.0;
            Rect::new(
                params.scroll.x + (origin.x + area.x - m) / s,
                params.scroll.y + (origin.y + area.y - m) / s,
                (area.width + 2.0 * m) / s,
                (area.height + 2.0 * m) / s,
            )
        }
    };
    let rows = u64::from(budget_rows);
    let pixels = rows.saturating_mul(u64::from(width));
    let mask_budget = rows
        .saturating_mul(u64::from(width) + 2 * ROW_COST_PIXELS)
        .saturating_mul(4);
    let mut r = Rasterizer {
        target: data,
        target_size: (width, height),
        origin,
        on_grid,
        params,
        whole_scroll: params.whole_device_scroll(),
        layers: Vec::new(),
        budget: Budget {
            max_layer_pixels: MAX_GROUP_LAYER_PIXELS.max(pixels.saturating_mul(4)),
            max_mask_pixels: MAX_MASK_PIXELS.max(mask_budget),
            max_filter_pixels: MAX_FILTER_PIXELS.max(pixels.saturating_mul(8)),
            max_transform_pixels: MAX_TRANSFORM_PIXELS.max(pixels.saturating_mul(8)),
            max_path_work: images.path_work().unwrap_or(path::MAX_PATH_WORK),
            ..Budget::default()
        },
        clips: Vec::new(),
        mask: None,
        vectors,
        share,
        translation: Point::default(),
        visible: viewport,
        region,
        viewport_scroll: params.viewport_scroll,
        fixed_origin: params.viewport_scroll,
        viewport_clip: None,
        depth: 0,
        frames: FrameNesting::default(),
        sticky: StickyCache::default(),
        image_blend: None,
        nearest_images: false,
        tile: None,
    };
    r.run(&list.items, 0..list.items.len(), ends, fonts, images);
    // Close unbalanced groups.
    while !r.layers.is_empty() {
        r.pop_layer(images, fonts);
    }
    r.budget.skipped
}
