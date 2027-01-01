//! Paints the content of an inline `<svg>` element (ADR 0023) into the
//! display list: path items with their transforms from user units to the
//! list's coordinates, and opacity groups.
//!
//! The content is clipped to the content box when the element's
//! `overflow` clips (the user-agent style sheet sets `overflow: hidden`).
//! Chromium clips at the content box, not the padding box (measured,
//! `tools/probes/inline-svg.json`, case `paint-viewbox-mapping`).
//!
//! A clip path (`clip-path: url(#id)`) that is one axis-aligned rectangle
//! becomes a clip rectangle, which the rasterizer snaps to device pixels
//! (Chromium anti-aliases its edge: a deviation of at most one pixel row
//! or column, and none for the icons that clip to their own `viewBox`).
//! Any other clip path becomes a group that the rasterizer multiplies by
//! the coverage of the clip shapes ([`DisplayItem::PushSvgClip`]).
//!
//! A `mask` element (ADR 0194) becomes a mask group whose layers hold the items
//! of the element's content. The paints of the paths (gradients and patterns)
//! are in the space of the path and stay as they are; the rasterizer converts
//! the content of a pattern with [`items`] for the pixels of its tile.
//!
//! The `filter` of an element (ADR 0215) works in the user space of the element, at
//! the resolution of the device: its axes are those of the list but for a scale. Where
//! the element is rotated or skewed, the filter group is inside a transform group that
//! holds the rest of its matrix.

use std::sync::Arc;

use swb_dom::NodeId;
use swb_layout::svg::{
    ClipPath, ClipRegion, HitShape, SvgContent, SvgDrawItem, SvgFilter, SvgGlyphs, SvgImage,
    SvgMaskLayer,
};
use swb_layout::{GroupTransform, Matrix, Point, PositionedGlyph, Rect, Size};
use swb_style::{ComputedStyle, FilterFunction, FilterGraph};

use crate::display_list::{DisplayItem, ImageRef, SvgText, path_bounds, smoothing_for};
use crate::group_bounds::{finish_groups, union_areas};
use crate::mask::{MaskLayer, MaskLayerImage};
use crate::missing_image;

/// `content` moved to a whole device pixel at `scale` device pixels per
/// CSS px. Chromium paints the content of an `<svg>` from the pixel-snapped
/// origin of its content box (measured on the Ars Technica logo at
/// y = 297.5: the circle covers whole rows from 298), without changing
/// its size.
fn snap_origin(content: Rect, scale: f32) -> Rect {
    if !(scale.is_finite() && scale > 0.0) {
        return content;
    }
    let snap = |v: f32| (v * scale).round() / scale;
    Rect::new(
        snap(content.x),
        snap(content.y),
        content.width,
        content.height,
    )
}

/// Where the content of an inline `<svg>` draws.
pub(crate) trait Canvas {
    fn push(&mut self, item: DisplayItem);

    /// Draws the box of the `foreignObject` element `node` of the content, which is the next
    /// one in document order. `to_list` maps the content box to the coordinates of the list
    /// at this place.
    fn html(&mut self, node: NodeId, to_list: &Matrix);
}

/// For the content of a pattern or of a mask, which has no HTML.
impl Canvas for Vec<DisplayItem> {
    fn push(&mut self, item: DisplayItem) {
        Vec::push(self, item);
    }

    fn html(&mut self, _: NodeId, _: &Matrix) {}
}

/// Draws `svg` into the content box `content` (list
/// coordinates) of an element with style `style`.
pub(crate) fn paint(
    list: &mut dyn Canvas,
    svg: &SvgContent,
    style: &ComputedStyle,
    content: Rect,
    scale: f32,
) {
    let content = snap_origin(content, scale);
    let mut items = Vec::new();
    svg.draw(Size::new(content.width, content.height), &mut items);
    if items.is_empty() {
        return;
    }
    let clips_overflow = style.overflow_x.clips() || style.overflow_y.clips();
    if clips_overflow {
        list.push(DisplayItem::PushClip(content));
    }
    let origin = Matrix::translate(content.x, content.y);
    let viewport = Rect::new(0.0, 0.0, content.width, content.height);
    let clipped = clips_overflow.then_some(viewport);
    convert(items, &origin, clipped, list);
    if clips_overflow {
        list.push(DisplayItem::PopClip);
    }
}

/// The display items of `items`, the content of a pattern or of a mask, that
/// `origin` maps to the coordinates of the result; without the bounds of the
/// groups.
pub(crate) fn items(
    items: impl IntoIterator<Item = SvgDrawItem>,
    origin: &Matrix,
) -> Vec<DisplayItem> {
    let mut out = Vec::new();
    convert(items, origin, None, &mut out);
    out
}

/// Draws `items` on `canvas`. `origin` maps the content box
/// to the coordinates of the list; the part `clipped` of the content box is
/// visible (`None`: all of it).
fn convert(
    items: impl IntoIterator<Item = SvgDrawItem>,
    origin: &Matrix,
    clipped: Option<Rect>,
    canvas: &mut dyn Canvas,
) {
    // The kind of each open clip.
    let mut clips: Vec<ClipKind> = Vec::new();
    // Inside a filter group: `origin` outside of it, and whether it has a transform group.
    let mut filters: Vec<(Matrix, bool)> = Vec::new();
    let mut current = *origin;
    for item in items {
        let here = current;
        let origin = &here;
        let next = match item {
            SvgDrawItem::PushOpacity(opacity, blend) => {
                DisplayItem::opacity_group(opacity.max(0.0), blend)
            }
            SvgDrawItem::PopOpacity => DisplayItem::PopOpacity,
            // A clip rectangle that contains the content box clips nothing
            // that the content box clip does not (the usual icon: a
            // `clipPath` of the size of the `viewBox`).
            SvgDrawItem::PushClip(ClipRegion::Rect(rect))
                if filters.is_empty()
                    && clipped.is_some_and(|clipped| rect.contains_rect(&clipped, 1e-3)) =>
            {
                clips.push(ClipKind::Redundant);
                continue;
            }
            SvgDrawItem::PushClip(ClipRegion::Rect(rect)) => {
                clips.push(ClipKind::Rect);
                DisplayItem::PushClip(origin.map_rect(&rect))
            }
            SvgDrawItem::PushClip(ClipRegion::Path(clip)) => {
                clips.push(ClipKind::Path);
                DisplayItem::PushSvgClip {
                    bounds: clip_extent(&clip, origin),
                    clip,
                    transform: *origin,
                    rect_fallback: false,
                    backdrop_root: false,
                }
            }
            SvgDrawItem::PopClip => match clips.pop() {
                Some(ClipKind::Rect) => DisplayItem::PopClip,
                Some(ClipKind::Path) => DisplayItem::PopSvgClip,
                Some(ClipKind::Redundant) | None => continue,
            },
            SvgDrawItem::PushMask(layers) => mask_group(&layers, origin),
            SvgDrawItem::PopMask => DisplayItem::PopMask,
            SvgDrawItem::PushFilter(filter) => {
                let (group, rest) = filter_group(&filter, origin);
                filters.push((*origin, rest.is_some()));
                if let Some((transform, inside)) = rest {
                    canvas.push(transform_group(transform));
                    current = inside;
                }
                group
            }
            SvgDrawItem::PopFilter => {
                let (outside, transformed) = filters.pop().unwrap_or((*origin, false));
                current = outside;
                if transformed {
                    canvas.push(DisplayItem::PopFilter);
                    DisplayItem::PopTransform
                } else {
                    DisplayItem::PopFilter
                }
            }
            SvgDrawItem::Fill {
                path,
                transform,
                paint,
                rule,
                anti_alias,
            } => DisplayItem::FillPath {
                path,
                transform: origin.multiply(&transform),
                paint,
                rule,
                anti_alias,
            },
            SvgDrawItem::Stroke {
                path,
                transform,
                paint,
                stroke,
                anti_alias,
            } => DisplayItem::StrokePath {
                path,
                transform: origin.multiply(&transform),
                paint,
                stroke,
                anti_alias,
            },
            SvgDrawItem::Text(run) => {
                glyphs(&run, origin, &mut |item| canvas.push(item));
                continue;
            }
            SvgDrawItem::Image(image) => {
                picture(&image, origin, &mut |item| canvas.push(item));
                continue;
            }
            SvgDrawItem::Html(node) => {
                canvas.html(node, origin);
                continue;
            }
            SvgDrawItem::Hit(hit) => hit_shape(&hit, origin),
        };
        canvas.push(next);
    }
}

fn hit_shape(hit: &HitShape, origin: &Matrix) -> DisplayItem {
    DisplayItem::HitShape {
        node: hit.node,
        path: Arc::clone(&hit.path),
        transform: origin.multiply(&hit.transform),
        fill: hit.fill,
        stroke_width: hit.stroke_width,
    }
}

/// The item that starts the group of the masks `layers`, which `origin` maps.
fn mask_group(layers: &[SvgMaskLayer], origin: &Matrix) -> DisplayItem {
    let layers: Arc<[MaskLayer]> = layers
        .iter()
        .map(|layer| mask_layer(layer, origin))
        .collect();
    DisplayItem::PushMask {
        bounds: layers
            .iter()
            .map(MaskLayer::extent)
            .fold(None, union_areas)
            .unwrap_or_default(),
        layers,
    }
}

/// Gives the items of the picture of an `image` element to `push`. An image goes into an
/// upright rectangle, so a matrix that turns, skews or mirrors it is a transform group. So is
/// one that stretches an SVG image, which is drawn for the size of its rectangle.
fn picture(image: &SvgImage, origin: &Matrix, push: &mut dyn FnMut(DisplayItem)) {
    let mut total = origin.multiply(&image.transform);
    if image.missing {
        missing_image::icon(image.picture, &total).for_each(push);
        return;
    }
    let (mut picture, mut area) = (image.picture, image.area);
    if let Some(size) = image.drawn_for {
        let (sx, sy) = (picture.width / size.width, picture.height / size.height);
        if !(sx.is_finite() && sy.is_finite() && sx > 0.0 && sy > 0.0) {
            return;
        }
        let place = Matrix::new(sx, 0.0, 0.0, sy, picture.x, picture.y);
        total = total.multiply(&place);
        picture = Rect::new(0.0, 0.0, size.width, size.height);
        area = picture;
    }
    let item = |matrix: &Matrix| {
        let rect = matrix.map_rect(&picture);
        DisplayItem::Image {
            image: ImageRef::Node(image.node),
            rect,
            tile: rect,
            clip: matrix.map_rect(&area),
            pixelated: image.pixelated,
            snapped: false,
        }
    };
    let stretches = image.drawn_for.is_some() && (total.a - total.d).abs() > 1e-4 * total.a.abs();
    if total.b == 0.0 && total.c == 0.0 && total.a > 0.0 && total.d > 0.0 && !stretches {
        push(item(&total));
        return;
    }
    // The group has the resolution of the list: the scale stays inside.
    let (mut sx, mut sy) = (total.a.hypot(total.b), total.c.hypot(total.d));
    if image.drawn_for.is_some() {
        sx = sx.max(sy);
        sy = sx;
    }
    let scaled = Matrix::new(sx, 0.0, 0.0, sy, 0.0, 0.0);
    let Some(unscaled) = scaled.invert() else {
        return;
    };
    push(transform_group(total.multiply(&unscaled)));
    push(item(&scaled));
    push(DisplayItem::PopTransform);
}

/// Gives the items of glyphs to `push`. Pictures have the size that the matrix gives them;
/// those that are turned or stretched are in a transform group.
fn glyphs(run: &SvgGlyphs, origin: &Matrix, push: &mut dyn FnMut(DisplayItem)) {
    let total = origin.multiply(&run.transform);
    if let Some(ink) = run.ink {
        push(DisplayItem::SvgText(Arc::new(SvgText {
            transform: total,
            font: run.font,
            size: run.size,
            glyphs: Arc::clone(&run.glyphs),
            stroke: run.stroke,
            ink,
            color: run.color,
            smoothing: smoothing_for(run.smoothing, run.color),
        })));
        return;
    }
    let item = |scale: f32, at: Point| {
        let glyphs = if scale == 1.0 {
            Arc::clone(&run.glyphs)
        } else {
            let scaled = |g: &PositionedGlyph| PositionedGlyph {
                id: g.id,
                x: g.x * scale,
                y: g.y * scale,
            };
            run.glyphs.iter().map(scaled).collect()
        };
        DisplayItem::Text {
            origin: at,
            font: run.font,
            size: run.size * scale,
            glyphs,
            color: run.color,
            smoothing: smoothing_for(run.smoothing, run.color),
        }
    };
    let Matrix { a, b, c, d, .. } = total;
    if b == 0.0 && c == 0.0 && a > 0.0 && (a - d).abs() <= a * 1e-4 {
        push(item(a, Point::new(total.e, total.f)));
        return;
    }
    // The group has the resolution of the list: the scale stays inside.
    let scale = a.hypot(b).max(c.hypot(d));
    let Some(unscaled) = Matrix::new(scale, 0.0, 0.0, scale, 0.0, 0.0).invert() else {
        return;
    };
    push(transform_group(total.multiply(&unscaled)));
    push(item(scale, Point::default()));
    push(DisplayItem::PopTransform);
}

/// The start of a group with `transform`, without its bounds.
pub(crate) fn transform_group(transform: Matrix) -> DisplayItem {
    DisplayItem::PushTransform {
        transform: GroupTransform::Matrix(transform),
        bounds: Rect::default(),
        hit_bounds: Rect::default(),
        fixed_bounds: None,
        composited: false,
    }
}

/// The item that starts the group of `filter`, whose content box is at `origin`. If the
/// element is rotated or skewed, also the transform of the group around it, and where the
/// content box is inside.
fn filter_group(filter: &SvgFilter, origin: &Matrix) -> (DisplayItem, Option<(Matrix, Matrix)>) {
    let total = origin.multiply(&filter.matrix);
    let [a, b, c, d] = [total.a, total.b, total.c, total.d];
    let (scale, rest) = if b == 0.0 && c == 0.0 {
        ([a, d], None)
    } else {
        ([a.hypot(b), c.hypot(d)], Some(total))
    };
    // A matrix without an area draws nothing; neither does the content.
    let inside = rest.and_then(|total| {
        let scaled = Matrix::new(scale[0], 0.0, 0.0, scale[1], 0.0, 0.0);
        let transform = total.multiply(&scaled.invert()?);
        Some((transform, transform.invert()?.multiply(origin)))
    });
    let place = if inside.is_some() {
        [0.0, 0.0]
    } else {
        [total.e, total.f]
    };
    let functions = (filter.functions.iter()).map(|f| scaled(f, scale, place));
    let group = DisplayItem::PushFilter {
        filter: functions.collect(),
        current_color: filter.color,
        bounds: Rect::default(),
        fixed_bounds: None,
        escapes_clips: false,
    };
    (group, inside)
}

/// `function` with its lengths, in user units, in px of the list: `scale` px per unit,
/// with the origin of the user space at `origin`.
fn scaled(function: &FilterFunction, scale: [f32; 2], origin: [f32; 2]) -> FilterFunction {
    let size = (scale[0] * scale[1]).abs().sqrt();
    match function {
        FilterFunction::Blur(sigma) => FilterFunction::Blur(sigma * size),
        FilterFunction::DropShadow(shadow) => {
            let mut shadow = *shadow;
            shadow.x *= scale[0];
            shadow.y *= scale[1];
            shadow.blur *= size;
            FilterFunction::DropShadow(shadow)
        }
        FilterFunction::Graph(graph) => FilterFunction::Graph(Arc::new(FilterGraph {
            scale,
            origin,
            ..FilterGraph::clone(graph)
        })),
        other => other.clone(),
    }
}

/// The items that start and end the clip `region`, which `origin` maps to the
/// coordinates of the list.
pub(crate) fn clip_items(region: ClipRegion, origin: &Matrix) -> Option<[DisplayItem; 2]> {
    let clip = [SvgDrawItem::PushClip(region), SvgDrawItem::PopClip];
    <[DisplayItem; 2]>::try_from(items(clip, origin)).ok()
}

/// The mask layer of the `mask` element of `layer`.
pub(crate) fn mask_layer(layer: &SvgMaskLayer, origin: &Matrix) -> MaskLayer {
    // The content is inside a clip to the area of the mask.
    let area = match layer.items.first() {
        Some(SvgDrawItem::PushClip(region)) => region_extent(region, origin),
        _ => Rect::default(),
    };
    let image = if area.width > 0.0 && area.height > 0.0 {
        let mut items = items(layer.items.iter().cloned(), origin);
        finish_groups(&mut items);
        MaskLayerImage::Content {
            items: Arc::from(items),
            images: Arc::clone(&layer.images),
            area,
        }
    } else {
        MaskLayerImage::Empty
    };
    MaskLayer {
        image,
        luminance: layer.luminance,
        composite: layer.composite,
        clip: None,
    }
}

/// What a pushed clip became in the display list.
enum ClipKind {
    /// A clip rectangle.
    Rect,
    /// A group that is multiplied by the coverage of a clip path.
    Path,
    /// Nothing.
    Redundant,
}

/// An area (list coordinates, `origin` from the content box) that contains
/// everything inside the clip path: the shapes' bounds, inside the extent of
/// the `outer` region.
fn clip_extent(clip: &ClipPath, origin: &Matrix) -> Rect {
    let shapes = clip
        .shapes
        .iter()
        .map(|s| path_bounds(&s.path, &origin.multiply(&s.transform), 0.0))
        .reduce(|a, b| a.union(&b));
    let Some(shapes) = shapes else {
        return Rect::default();
    };
    match &clip.outer {
        None => shapes,
        Some(outer) => shapes
            .intersection(&region_extent(outer, origin))
            .unwrap_or_default(),
    }
}

fn region_extent(region: &ClipRegion, origin: &Matrix) -> Rect {
    match region {
        ClipRegion::Rect(r) => origin.map_rect(r),
        ClipRegion::Path(p) => clip_extent(p, origin),
    }
}
