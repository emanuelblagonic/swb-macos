//! The `image` element in inline SVG: a picture in a rectangle (SVG 2 §12.3,
//! <https://svgwg.org/svg2-draft/embedded.html#ImageElement>, ADR 0216).
//!
//! The engine loads the image as that of an `img` element, and paint asks for it by
//! the element. Layout gives the rectangle: the `x`, `y`, `width` and `height` properties,
//! where `auto` is the natural size or ratio of the image, and `preserveAspectRatio`,
//! which fits the picture into it. An image that is not loaded or is broken has no
//! natural size, but the element keeps its box.

use std::collections::HashSet;
use std::sync::Arc;

use swb_dom::{ElementData, NodeId};
use swb_style::{ComputedStyle, LengthPercentage, PointerEvents, Size as StyleSize, Visibility};

use super::draw::{SvgDrawItem, Viewport};
use super::references::DrawPaint;
use super::viewport::{PreserveAspectRatio, view_box_transform};
use super::{Builder, animated_attr, is_negative, resolve_point, shape_size};
use crate::MissingImage;
use crate::geom::{Matrix, Rect, Size, clamp_length};
use crate::replaced::{DEFAULT_OBJECT_SIZE, NaturalReads, NaturalSize, NaturalUse};

/// The geometry of an `image` element.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ImageGeometry {
    /// The element, also in the copy of a `use`.
    node: NodeId,
    x: LengthPercentage,
    y: LengthPercentage,
    /// The width and height; `None` for `auto`.
    width: Option<LengthPercentage>,
    height: Option<LengthPercentage>,
    /// The natural size of its image.
    natural: NaturalSize,
    /// Whether it is an SVG image.
    vector: bool,
    /// Whether the image failed.
    missing: bool,
    fit: PreserveAspectRatio,
}

/// The picture of an `image` element.
#[derive(Clone, Debug, PartialEq)]
pub struct SvgImage {
    /// The element that has the image.
    pub node: NodeId,
    /// Where the whole picture goes, in user units.
    pub picture: Rect,
    /// The size that an SVG image is drawn for before it is stretched to `picture`; `None`
    /// for an image of pixels.
    pub drawn_for: Option<Size>,
    /// The rectangle of the element, which clips the picture.
    pub area: Rect,
    /// From user units to the content box.
    pub transform: Matrix,
    /// True for an `image-rendering` that takes the nearest pixel.
    pub pixelated: bool,
    /// True if the icon of a missing image is in the place of the picture (ADR 0224).
    pub missing: bool,
}

impl Builder<'_> {
    /// The geometry of the `image` element `e` with `style`.
    pub(super) fn image_geometry(
        &mut self,
        node: NodeId,
        e: &ElementData,
        style: &ComputedStyle,
    ) -> ImageGeometry {
        let g = style.svg_geometry();
        let (width, height) = (image_size(&style.width), image_size(&style.height));
        let par = animated_attr(self.smil, node, e, "preserveAspectRatio");
        let fit = PreserveAspectRatio::parse(par);
        let vector = self.images.sizes.is_vector(node);
        let reads = match (&width, &height) {
            // Only the picture depends on the image. An SVG image fills the rectangle
            // unless it is stretched, and an image of pixels needs its ratio unless
            // it is stretched ([`ImageGeometry::picture`]).
            (Some(_), Some(_)) => match (vector, fit.align.is_none()) {
                (true, true) => NaturalReads::All,
                (false, false) => NaturalReads::Ratio,
                _ => NaturalReads::Nothing,
            },
            _ => NaturalReads::All,
        };
        let (used, natural) = NaturalUse::of_svg(node, vector, reads, self.images.sizes);
        self.images.uses.borrow_mut().push(used);
        ImageGeometry {
            node,
            x: g.x.clone(),
            y: g.y.clone(),
            width,
            height,
            natural,
            vector,
            missing: self.images.sizes.missing(node) == Some(MissingImage::Failed),
            fit,
        }
    }
}

/// A width or height of an `image`: `None` for `auto` and for a negative one. Another
/// keyword is 0.
fn image_size(computed: &StyleSize) -> Option<LengthPercentage> {
    match computed {
        StyleSize::Auto => None,
        StyleSize::LengthPercentage(length) if is_negative(length) => None,
        other => Some(shape_size(other)),
    }
}

impl ImageGeometry {
    /// The rectangle of the element in `viewport`.
    pub(super) fn area(&self, viewport: Viewport) -> Rect {
        let size = (viewport.width, viewport.height);
        let origin = resolve_point(&self.x, &self.y, size);
        let used = |length: &Option<LengthPercentage>, basis: f32| {
            let length = length.as_ref()?.resolve(basis);
            Some(if length.is_finite() { length } else { 0.0 })
        };
        let (width, height) = (
            used(&self.width, viewport.width),
            used(&self.height, viewport.height),
        );
        let natural = self.natural.concrete(DEFAULT_OBJECT_SIZE);
        let ratio = self.natural.ratio;
        let (width, height) = match (width, height) {
            (Some(width), Some(height)) => (width, height),
            (Some(width), None) => (width, ratio.map_or(natural.1, |r| width / r)),
            (None, Some(height)) => (ratio.map_or(natural.0, |r| height * r), height),
            (None, None) => natural,
        };
        let length = |v: f32| clamp_length(v.max(0.0));
        Rect::new(origin.x, origin.y, length(width), length(height))
    }

    /// The picture of an element with `style` and the rectangle `area`, which `transform`
    /// maps to the content box; `None` if it shows nothing.
    pub(super) fn picture(
        &self,
        style: &ComputedStyle,
        area: Rect,
        transform: Matrix,
    ) -> Option<SvgImage> {
        let visible = style.visibility == Visibility::Visible;
        if !(visible && area.width > 0.0 && area.height > 0.0) {
            return None;
        }
        // An image without a ratio has the size of the rectangle. So has an SVG image, whose
        // own `preserveAspectRatio` places the content; only `none` stretches it from its
        // natural size (Chrome 159, measured; ADR 0216).
        let size = (area.width, area.height);
        let drawn_for = self.vector.then(|| {
            let natural = self.fit.align.is_none().then_some(self.natural);
            let (width, height) = natural.map_or(size, |natural| natural.concrete(size));
            Size::new(width, height)
        });
        let mut fit = self.fit;
        let ratio = if self.missing {
            // The whole icon, which is a square.
            fit.slice = false;
            Some(1.0)
        } else {
            self.natural.ratio.filter(|_| !self.vector)
        };
        let picture = ratio.map_or(area, |ratio| {
            let whole = Rect::new(0.0, 0.0, ratio, 1.0);
            let size = Size::new(area.width, area.height);
            view_box_transform(whole, fit, size)
                .map_rect(&whole)
                .translate(area.origin())
        });
        Some(SvgImage {
            node: self.node,
            picture,
            drawn_for,
            area,
            transform,
            pixelated: style.image_rendering.nearest(),
            missing: self.missing,
        })
    }
}

/// The elements whose images `items` draw, also inside the patterns and masks that they use.
pub(super) fn images_in(items: &[SvgDrawItem]) -> Arc<[NodeId]> {
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    // Many shapes can have one pattern: its list is read once.
    let mut lists = HashSet::new();
    let mut add = |nodes: &Arc<[NodeId]>| {
        if lists.insert(nodes.as_ptr()) {
            found.extend(nodes.iter().filter(|n| seen.insert(**n)));
        }
    };
    let mut own = Vec::new();
    for item in items {
        match item {
            SvgDrawItem::Image(image) => own.push(image.node),
            SvgDrawItem::Fill {
                paint: DrawPaint::Pattern(pattern),
                ..
            }
            | SvgDrawItem::Stroke {
                paint: DrawPaint::Pattern(pattern),
                ..
            } => add(&pattern.images),
            SvgDrawItem::PushMask(layers) => layers.iter().for_each(|layer| add(&layer.images)),
            _ => {}
        }
    }
    add(&own.into());
    found.into()
}

/// True if events find the rectangle of an `image` with `style`: unlike for a shape, its
/// paints do not count (SVG 2 §16.4; Chrome 159).
pub(super) fn is_hit(style: &ComputedStyle) -> bool {
    !style.is_inert
        && match style.pointer_events {
            PointerEvents::None => false,
            PointerEvents::Auto
            | PointerEvents::VisiblePainted
            | PointerEvents::VisibleFill
            | PointerEvents::VisibleStroke
            | PointerEvents::Visible => style.visibility == Visibility::Visible,
            PointerEvents::Painted
            | PointerEvents::Fill
            | PointerEvents::Stroke
            | PointerEvents::All => true,
        }
}
