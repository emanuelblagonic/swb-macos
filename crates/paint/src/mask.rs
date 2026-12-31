//! CSS masks (CSS Masking 1 §7,
//! <https://www.w3.org/TR/css-masking-1/#positioned-masks>).
//!
//! A masked box paints itself and its descendants into a group
//! ([`crate::DisplayItem::PushMask`] to `PopMask`), like an opacity group.
//! [`layers`] computes the mask layers of the box for the display list:
//! each layer image is positioned, sized, tiled and clipped like a
//! background layer (`crate::background`), with `mask-origin` and
//! `mask-clip` instead of the background boxes. When the group closes, the
//! rasterizer renders each layer, takes its alpha or its luminance
//! ([`coverage`]), composites the layers from the bottom up
//! ([`composite`]) and multiplies the group's pixels by the result.
//!
//! Chromium is the reference where the specification leaves room
//! (measured with Chromium 148):
//!
//! - A layer whose image has not loaded, failed to load, or refers to an
//!   SVG `<mask>` element, a `none` layer and an image of size zero draw
//!   nothing and do not take part in the composite (with one layer, the box
//!   is hidden).
//! - A layer composites only inside its `mask-clip` area; outside it the
//!   result of the layers below stays.
//! - With `no-clip`, the mask painting area is the bounding box of the
//!   border box, the outline and the descendants that have their own layer
//!   in Chromium (positioned ones, and ones with opacity or a mask) with
//!   their overflow; in-flow overflow outside it stays hidden.
//! - A mask of the root element also masks the canvas background.
//! - Masks do not affect hit testing ([`crate::DisplayList::hit_test`]
//!   ignores them), and a masked box is not a containing block for
//!   positioned descendants.

use std::sync::Arc;

use swb_layout::svg::{BoxEffectsPass, BoxMask};
use swb_layout::{BoxFragment, Matrix, NaturalSize, Point, Rect, Size, StickyCache};
use swb_style::{
    BackgroundBox, BorderStyle, CompositeOperator, ComputedStyle, ConicGradient, Image,
    LinearGradient, MAX_MASK_LAYERS, MaskClip, MaskImage, MaskMode, RadialGradient, Rgba,
    TreeReference,
};

use crate::background;
use crate::display_list::{
    DisplayItem, ImageRef, ImageSizes, Radii, UNBOUNDED, layer_value, resolve_radii,
    with_descendants,
};
use crate::group_bounds::union_areas;
use crate::image::mul_255;
use crate::inline_svg;

/// One layer of a mask, in document coordinates (CSS px).
#[derive(Clone, Debug, PartialEq)]
pub struct MaskLayer {
    /// What the layer paints. Outside of it, the layer is transparent
    /// black.
    pub image: MaskLayerImage,
    /// True to use the luminance of the image (multiplied by its alpha)
    /// instead of its alpha.
    pub luminance: bool,
    /// How the layer combines with the layers below it (ignored for the
    /// bottom layer).
    pub composite: CompositeOperator,
    /// The mask painting area that `mask-clip` selects, with its corner
    /// radii (the inner radii, as for backgrounds). The layer draws and
    /// composites only inside it; outside, the result of the layers below
    /// stays. `None` for `no-clip`.
    pub clip: Option<(Rect, Radii)>,
}

/// The image of a mask layer.
#[derive(Clone, Debug, PartialEq)]
pub enum MaskLayerImage {
    /// Transparent black: `none`, or an image that is not available.
    Empty,
    /// Opaque in this area: an image that swb cannot draw, shown unmasked
    /// in the mask painting area.
    Opaque(Rect),
    /// An image, tiled as for backgrounds.
    Image {
        /// The image.
        image: ImageRef,
        /// The area the tiles cover, inside the mask painting area.
        area: Rect,
        /// The size and origin of one tile.
        tile: Rect,
    },
    /// A linear gradient; each tile contains the whole gradient.
    Gradient {
        /// The gradient.
        gradient: Arc<LinearGradient>,
        /// The current color for `currentColor` stops.
        current_color: Rgba,
        /// The area the tiles cover, inside the mask painting area.
        area: Rect,
        /// The size and origin of one tile.
        tile: Rect,
    },
    /// A radial gradient; each tile contains the whole gradient.
    RadialGradient {
        /// The gradient.
        gradient: Arc<RadialGradient>,
        /// The current color for `currentColor` stops.
        current_color: Rgba,
        /// The area the tiles cover, inside the mask painting area.
        area: Rect,
        /// The size and origin of one tile.
        tile: Rect,
    },
    /// A conic gradient; each tile contains the whole gradient.
    ConicGradient {
        /// The gradient.
        gradient: Arc<ConicGradient>,
        /// The current color for `currentColor` stops.
        current_color: Rgba,
        /// The area the tiles cover, inside the mask painting area.
        area: Rect,
        /// The size and origin of one tile.
        tile: Rect,
    },
    /// What items draw: for `background-clip: text` (ADR 0046) the glyphs of
    /// the box's text, their strokes and decoration lines, in opaque white,
    /// as `Text`, `TextStroke` and `Rect` items; for a `mask` element of
    /// inline SVG (ADR 0194) its content.
    Content {
        /// The items. Groups are balanced and have their bounds; there are no
        /// transform groups.
        items: Arc<[DisplayItem]>,
        /// The area outside which the layer is transparent: it contains
        /// everything the items draw.
        area: Rect,
    },
}

impl MaskLayer {
    /// The area outside which the layer is transparent, or `None` if it is
    /// transparent everywhere.
    pub(crate) fn extent(&self) -> Option<Rect> {
        let area = match &self.image {
            MaskLayerImage::Empty => return None,
            MaskLayerImage::Opaque(area)
            | MaskLayerImage::Image { area, .. }
            | MaskLayerImage::Gradient { area, .. }
            | MaskLayerImage::RadialGradient { area, .. }
            | MaskLayerImage::ConicGradient { area, .. }
            | MaskLayerImage::Content { area, .. } => *area,
        };
        (area.width > 0.0 && area.height > 0.0).then_some(area)
    }
}

/// The boxes of a masked box that mask layers use, in document
/// coordinates.
pub(crate) struct MaskBoxes {
    border: Rect,
    padding: Rect,
    content: Rect,
    /// The mask painting area of `no-clip`: the border box, the outline
    /// and the descendants with their own layer.
    ink: Rect,
    /// The corner radii of the border box.
    radii: Radii,
}

impl MaskBoxes {
    /// The boxes of `b`, whose parent's border box starts at `origin`;
    /// `layered` is the area of its descendants with their own layer (see
    /// [`needs_positioned_area`]).
    pub(crate) fn of(b: &BoxFragment, origin: Point, layered: Option<Rect>) -> Self {
        // The mask covers the whole box; a piece shows its part of it.
        // (Chrome 159 does not mask a box in several columns at all.)
        let whole = b.slice().map(|slice| slice.whole_box(b));
        let b = whole.as_ref().unwrap_or(b);
        let border = b.border_rect.translate(origin);
        let style = &b.style;
        // An outline extends `width + offset` outside the border box;
        // Chromium's focus ring (`auto`) is drawn around the box and its
        // descendants, up to 3 px outside the offset.
        let outline = match style.outline_style.border_style() {
            None => Some(with_descendants(b, origin).outset(style.outline_offset + 3.0)),
            Some(BorderStyle::None) => None,
            Some(_) if style.outline_width <= 0.0 => None,
            Some(_) => Some(border.outset(style.outline_width + style.outline_offset)),
        };
        MaskBoxes {
            border,
            radii: resolve_radii(style, border),
            padding: b.padding_rect().translate(origin),
            content: b.content_rect().translate(origin),
            ink: [outline, layered]
                .into_iter()
                .flatten()
                .fold(border, |ink, r| ink.union(&r)),
        }
    }

    fn positioning_area(&self, origin: BackgroundBox) -> Rect {
        match origin {
            BackgroundBox::BorderBox | BackgroundBox::Text => self.border,
            BackgroundBox::PaddingBox => self.padding,
            BackgroundBox::ContentBox => self.content,
        }
    }

    fn painting_area(&self, clip: MaskClip) -> Rect {
        match clip {
            MaskClip::BorderBox => self.border,
            MaskClip::PaddingBox => self.padding,
            MaskClip::ContentBox => self.content,
            MaskClip::NoClip => self.ink,
        }
    }

    /// The painting area that `clip` selects with its corner radii, or
    /// `None` for `no-clip`.
    fn clip_area(&self, clip: MaskClip) -> Option<(Rect, Radii)> {
        (clip != MaskClip::NoClip).then(|| {
            let area = self.painting_area(clip);
            let radii = background::inner_radii(self.radii, self.border, area);
            (area, radii)
        })
    }
}

/// True if the mask of a box with `style` needs the area of its positioned
/// descendants and nested groups: with `no-clip`, Chromium's mask painting
/// area is the bounding box of the border box, the outline and the
/// descendants with their own layer (positioned, opacity, mask), with
/// their own overflow.
pub(crate) fn needs_positioned_area(style: &ComputedStyle) -> bool {
    style.has_mask() && style.mask_clip.contains(&MaskClip::NoClip)
}

/// The ink of `items` inside the clips that they open themselves (a
/// `PopClip` without a `PushClip` in `items` is ignored): the area that a
/// descendant with its own layer draws, for the `no-clip` area. Chromium
/// clips that area by the descendant's own overflow clip, not by those of
/// the boxes around it. Content fixed to the viewport is not clipped, and
/// transform groups map their content (fixed and sticky groups at scroll
/// offset 0; deliberate simplification: the area does not follow the
/// scroll offset).
pub(crate) fn clipped_ink<'a>(items: impl IntoIterator<Item = &'a DisplayItem>) -> Option<Rect> {
    let mut ink = ClippedInk::new();
    for item in items {
        ink.feed(item);
    }
    ink.area
}

/// The state of [`clipped_ink`] while it reads the items one at a time.
struct ClippedInk {
    /// The open clips; `None` for a clip that hides everything.
    clips: Vec<Option<Rect>>,
    /// The transform of the open transform groups, and those around them.
    matrix: Matrix,
    outer: Vec<Matrix>,
    /// The offsets of sticky groups (at scroll offset 0).
    sticky: StickyCache,
    area: Option<Rect>,
}

impl ClippedInk {
    fn new() -> ClippedInk {
        ClippedInk {
            clips: Vec::new(),
            matrix: Matrix::IDENTITY,
            outer: Vec::new(),
            sticky: StickyCache::default(),
            area: None,
        }
    }

    fn feed(&mut self, item: &DisplayItem) {
        match item {
            DisplayItem::PushClip(rect) => {
                let rect = self.matrix.map_visible(rect);
                let clip = match self.clips.last() {
                    None => Some(rect),
                    Some(outer) => outer.and_then(|c| c.intersection(&rect)),
                };
                self.clips.push(clip);
            }
            DisplayItem::PushViewportClip => self.clips.push(Some(UNBOUNDED)),
            DisplayItem::PopClip => {
                self.clips.pop();
            }
            DisplayItem::PushTransform { transform, .. } => {
                self.outer.push(self.matrix);
                self.matrix =
                    transform.resolve_with(&self.matrix, Point::default(), &mut self.sticky);
            }
            DisplayItem::PopTransform => {
                self.matrix = self.outer.pop().unwrap_or(Matrix::IDENTITY);
            }
            _ => {
                let ink = item.ink_bounds().and_then(|b| {
                    let b = self.matrix.map_visible(&b);
                    match self.clips.last() {
                        None => Some(b),
                        Some(clip) => clip.and_then(|c| b.intersection(&c)),
                    }
                });
                self.area = union_areas(self.area, ink);
            }
        }
    }
}

/// The area of the opacity, mask and transform groups in `items` that are
/// not inside another group of `items`: the [`clipped_ink`] of each group,
/// inside the bounds of a mask group. One pass over the items.
pub(crate) fn group_area<'a>(items: impl IntoIterator<Item = &'a DisplayItem>) -> Option<Rect> {
    let mut area: Option<Rect> = None;
    // The outermost open group: the ink of its items so far (the group's
    // own push and pop items have no ink) and the bounds of a mask.
    let mut open: Option<(ClippedInk, Option<Rect>)> = None;
    let mut depth = 0usize;
    for item in items {
        if is_group_start(item) {
            if depth == 0 {
                let bounds = match item {
                    DisplayItem::PushMask { bounds, .. }
                    | DisplayItem::PushSvgClip { bounds, .. } => Some(*bounds),
                    _ => None,
                };
                open = Some((ClippedInk::new(), bounds));
            }
            depth += 1;
        } else if matches!(
            item,
            DisplayItem::PopOpacity
                | DisplayItem::PopMask
                | DisplayItem::PopTransform
                | DisplayItem::PopSvgClip
        ) {
            depth = depth.saturating_sub(1);
        }
        if let Some((ink, _)) = &mut open {
            ink.feed(item);
        }
        if depth == 0 {
            area = union_areas(area, open.take().and_then(group_ink));
        }
    }
    // A group without its end (at the end of the items).
    union_areas(area, open.and_then(group_ink))
}

/// The ink of a group that [`group_area`] has read, inside the bounds of a
/// mask.
fn group_ink((ink, bounds): (ClippedInk, Option<Rect>)) -> Option<Rect> {
    let area = ink.area?;
    match bounds {
        Some(bounds) => area.intersection(&bounds),
        None => Some(area),
    }
}

fn is_group_start(item: &DisplayItem) -> bool {
    matches!(
        item,
        DisplayItem::PushOpacity { .. }
            | DisplayItem::PushMask { .. }
            | DisplayItem::PushSvgClip { .. }
            | DisplayItem::PushTransform { .. }
    )
}

/// The mask layers of a box with `style`, top first. The style keeps at
/// most [`MAX_MASK_LAYERS`] layers.
pub(crate) fn layers(
    style: &ComputedStyle,
    boxes: &MaskBoxes,
    (images, effects): (&dyn ImageSizes, &BoxEffectsPass<'_>),
) -> Vec<MaskLayer> {
    let layers = style.mask_image.iter().take(MAX_MASK_LAYERS).enumerate();
    let layers = layers.map(|(i, image)| {
        if let MaskImage::Reference(id) = image {
            return element_layer((style, i), id, boxes.border, effects);
        }
        MaskLayer {
            image: without_empty_tiles(layer_image(style, i, image, boxes, images)),
            luminance: layer_value(&style.mask_mode, i) == Some(&MaskMode::Luminance),
            composite: layer_value(&style.mask_composite, i)
                .copied()
                .unwrap_or_default(),
            clip: layer_value(&style.mask_clip, i).and_then(|&clip| boxes.clip_area(clip)),
        }
    });
    layers.collect()
}

/// Layer `i` for the `mask` element `id`; transparent if there is none, opaque if it
/// is past the limits.
fn element_layer(
    (style, i): (&ComputedStyle, usize),
    id: &TreeReference,
    border: Rect,
    effects: &BoxEffectsPass<'_>,
) -> MaskLayer {
    let size = Size::new(border.width, border.height);
    let image = match effects.mask(id, (style, i), size) {
        BoxMask::Layer(layer) => {
            return inline_svg::mask_layer(&layer, &Matrix::translate(border.x, border.y));
        }
        BoxMask::Missing => MaskLayerImage::Empty,
        BoxMask::PastLimits => MaskLayerImage::Opaque(UNBOUNDED),
    };
    MaskLayer {
        image,
        luminance: false,
        composite: layer_value(&style.mask_composite, i)
            .copied()
            .unwrap_or_default(),
        clip: None,
    }
}

/// `Empty` for an image of size zero: Chromium leaves such a layer out of
/// the composite, as `none` and an image that failed.
fn without_empty_tiles(image: MaskLayerImage) -> MaskLayerImage {
    match image {
        MaskLayerImage::Image { tile, .. }
        | MaskLayerImage::Gradient { tile, .. }
        | MaskLayerImage::RadialGradient { tile, .. }
        | MaskLayerImage::ConicGradient { tile, .. }
            if tile.width <= 0.0 || tile.height <= 0.0 =>
        {
            MaskLayerImage::Empty
        }
        image => image,
    }
}

/// The image of layer `i`, positioned and tiled.
fn layer_image(
    style: &ComputedStyle,
    i: usize,
    image: &MaskImage,
    boxes: &MaskBoxes,
    images: &dyn ImageSizes,
) -> MaskLayerImage {
    let (Some(&origin), Some(&clip), Some(size), Some(position_x), Some(position_y), Some(&repeat)) = (
        layer_value(&style.mask_origin, i),
        layer_value(&style.mask_clip, i),
        layer_value(&style.mask_size, i),
        layer_value(&style.mask_position_x, i),
        layer_value(&style.mask_position_y, i),
        layer_value(&style.mask_repeat, i),
    ) else {
        return MaskLayerImage::Empty;
    };
    let positioning = boxes.positioning_area(origin);
    let painting = boxes.painting_area(clip);
    let layer = background::Layer {
        size,
        position_x,
        position_y,
        repeat,
    };
    match image {
        // (The caller draws a `mask` element.)
        MaskImage::None | MaskImage::Failed | MaskImage::Reference(_) => MaskLayerImage::Empty,
        MaskImage::Unsupported => MaskLayerImage::Opaque(painting),
        MaskImage::Image(Image::Url(url)) => {
            let image = ImageRef::Url(Arc::clone(url));
            // Not loaded (yet, or ever): transparent black.
            let Some(natural) = images.size(&image) else {
                return MaskLayerImage::Empty;
            };
            let (tile, area) = background::tile(&layer, positioning, painting, &natural);
            MaskLayerImage::Image { image, area, tile }
        }
        MaskImage::Image(Image::LinearGradient(gradient)) => {
            // A gradient has no natural size (CSS Images 3 §3.1).
            let (tile, area) =
                background::tile(&layer, positioning, painting, &NaturalSize::default());
            MaskLayerImage::Gradient {
                gradient: Arc::clone(gradient),
                current_color: style.color,
                area,
                tile,
            }
        }
        MaskImage::Image(Image::RadialGradient(gradient)) => {
            let (tile, area) =
                background::tile(&layer, positioning, painting, &NaturalSize::default());
            MaskLayerImage::RadialGradient {
                gradient: Arc::clone(gradient),
                current_color: style.color,
                area,
                tile,
            }
        }
        MaskImage::Image(Image::ConicGradient(gradient)) => {
            let (tile, area) =
                background::tile(&layer, positioning, painting, &NaturalSize::default());
            MaskLayerImage::ConicGradient {
                gradient: Arc::clone(gradient),
                current_color: style.color,
                area,
                tile,
            }
        }
    }
}

/// The mask values (0 to 255) of a rendered layer: the alpha of each
/// pixel, or its luminance times its alpha. With premultiplied colors, the
/// latter is the luminance of the premultiplied values. The coefficients
/// are those of `feColorMatrix`'s `luminanceToAlpha`, applied to sRGB
/// values as Chromium does (CSS Masking 1 §7.10.1,
/// <https://www.w3.org/TR/css-masking-1/#MaskValues>).
pub(crate) fn coverage(premultiplied_rgba: &[u8], luminance: bool) -> Vec<u8> {
    premultiplied_rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            if luminance {
                let sum = 2125 * u32::from(r) + 7154 * u32::from(g) + 721 * u32::from(b);
                ((sum + 5000) / 10_000).min(255) as u8
            } else {
                a
            }
        })
        .collect()
}

/// Composites a layer (`source`) onto the result of the layers below it
/// (`destination`). `clip` is the coverage of the layer's painting area,
/// which `source` already includes: the operator applies inside it, and
/// outside it the destination stays (measured in Chromium; this makes
/// `subtract` with a `content-box` layer show the frame). It is only needed
/// if [`clears_without_source`].
pub(crate) fn composite(
    op: CompositeOperator,
    source: &[u8],
    clip: Option<&[u8]>,
    destination: &mut [u8],
) {
    let clip = clip.filter(|_| clears_without_source(op));
    for (i, (d, &s)) in destination.iter_mut().zip(source).enumerate() {
        let value = composite_value(op, s, *d);
        let kept = clip
            .and_then(|c| c.get(i))
            .map_or(0, |&c| mul_255(u32::from(*d), 255 - u32::from(c)));
        *d = (u32::from(value) + kept).min(255) as u8;
    }
}

/// True for the operators that give nothing where the source is transparent,
/// whatever the destination is.
pub(crate) fn clears_without_source(op: CompositeOperator) -> bool {
    use CompositeOperator as C;
    matches!(
        op,
        C::SourceOut | C::SourceIn | C::DestinationIn | C::Clear | C::Copy | C::DestinationAtop
    )
}

/// Composites one coverage value (0 to 255) of a layer (`source`) onto
/// the value of the layers below it (`destination`) with a Porter-Duff
/// operator. For coverage alone, `source-atop` keeps the destination and
/// `destination-atop` gives the source.
fn composite_value(op: CompositeOperator, source: u8, destination: u8) -> u8 {
    use CompositeOperator as C;
    let (s, d) = (u32::from(source), u32::from(destination));
    let value = match op {
        C::SourceOver | C::DestinationOver => s + mul_255(d, 255 - s),
        C::SourceOut => mul_255(s, 255 - d),
        C::SourceIn | C::DestinationIn => mul_255(s, d),
        C::Xor => mul_255(s, 255 - d) + mul_255(d, 255 - s),
        C::Clear => 0,
        C::Copy | C::DestinationAtop => s,
        C::SourceAtop => d,
        C::DestinationOut => mul_255(d, 255 - s),
        C::PlusLighter => s + d,
    };
    value.min(255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luminance_and_alpha() {
        // Opaque mid grey, half-transparent black, opaque white.
        let pixels = [128, 128, 128, 255, 0, 0, 0, 128, 255, 255, 255, 255];
        assert_eq!(coverage(&pixels, false), [255, 128, 255]);
        assert_eq!(coverage(&pixels, true), [128, 0, 255]);
    }

    #[test]
    fn composite_stays_inside_the_painting_area() {
        use CompositeOperator as Op;
        // A source that covers nothing, outside and inside the painting
        // area of the layer.
        for op in [Op::SourceOut, Op::SourceIn, Op::Clear, Op::Copy] {
            let mut destination = [255, 255];
            composite(op, &[0, 0], Some(&[0, 255]), &mut destination);
            assert_eq!(destination, [255, 0], "{op:?}");
        }
        let mut destination = [255, 255];
        composite(Op::Xor, &[0, 0], Some(&[0, 255]), &mut destination);
        assert_eq!(destination, [255, 255]);
    }

    #[test]
    fn operators_on_coverage() {
        use CompositeOperator as Op;
        // (operator, [s=255 d=255, s=255 d=0, s=0 d=255, s=128 d=128])
        let cases = [
            (Op::SourceOver, [255, 255, 255, 192]),
            (Op::SourceOut, [0, 255, 0, 64]),
            (Op::SourceIn, [255, 0, 0, 64]),
            (Op::Xor, [0, 255, 255, 128]),
            (Op::Clear, [0, 0, 0, 0]),
            (Op::Copy, [255, 255, 0, 128]),
            (Op::SourceAtop, [255, 0, 255, 128]),
            (Op::DestinationOut, [0, 0, 255, 64]),
            (Op::PlusLighter, [255, 255, 255, 255]),
        ];
        for (op, expected) in cases {
            let actual = [(255, 255), (255, 0), (0, 255), (128, 128)]
                .map(|(s, d)| composite_value(op, s, d));
            assert_eq!(actual, expected, "{op:?}");
        }
    }

    #[test]
    fn transparent_source() {
        let mut d = [255, 100, 0];
        composite(CompositeOperator::SourceIn, &[0; 3], None, &mut d);
        assert_eq!(d, [0, 0, 0]);
        let mut d = [255, 100, 0];
        composite(CompositeOperator::SourceOver, &[0; 3], None, &mut d);
        assert_eq!(d, [255, 100, 0]);
        let mut d = [255, 100, 0];
        composite(CompositeOperator::Xor, &[255; 3], None, &mut d);
        assert_eq!(d, [0, 155, 255]);
    }
}
